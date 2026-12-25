import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { compareFlows } from '../wire-parity.mjs';

const TOOL = fileURLToPath(new URL('../wire-parity.mjs', import.meta.url));

/**
 * Stands for a mock server: it prints an address that carries its process id, so that a test can
 * see which server a client was given and whether that server is gone.
 */
const SERVER = "console.log('url  http://mock/' + process.pid); setInterval(() => {}, 1000)";

/** Stands for a client that reached no server. */
const SILENT = `
  const fs = require('node:fs');
  const [out] = process.argv.slice(1);
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(out + '/requests.jsonl', '');
  fs.writeFileSync(out + '/result.json', JSON.stringify({ steps: [] }));
`;

/**
 * Stands for a client. It registers a channel and sends one request per word of `sends`. It adds
 * its run to a file in the directory it keeps, as a client adds to its storage.
 */
const CLIENT = `
  const fs = require('node:fs');
  const [out, kept, sends, step, pause] = process.argv.slice(1);
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, Number(pause ?? 0));
  fs.mkdirSync(out, { recursive: true });
  fs.mkdirSync(kept, { recursive: true });
  fs.appendFileSync(kept + '/runs', 'x');
  const line = (path, body) => JSON.stringify({ method: 'POST', path, headers: {}, query: {}, body, status: 200 });
  const paths = sends.split(' ').filter(Boolean).map((word) => line('/' + word, {}));
  paths.push(line('/runs-before', { count: fs.readFileSync(kept + '/runs', 'utf8').length - 1 }));
  fs.writeFileSync(out + '/requests.jsonl', [line('/api/web-channels', { channel: { locale_language: 'fr', locale_country: 'CA' } }), ...paths].join('\\n') + '\\n');
  const failed = step ? [{ index: 1, op: 'event', ok: false, error: step }] : [];
  fs.writeFileSync(out + '/result.json', JSON.stringify({ site: process.env.AIRSHIP_SITE, language: process.env.SEEN_LANGUAGE, steps: failed }));
`;

/**
 * Stands for a client with a window, whose requests are in the recording of its server and not in
 * its own output.
 */
const WINDOW = `
  const fs = require('node:fs');
  const [out, record, status, sent, url] = process.argv.slice(1);
  const line = (path, status) => JSON.stringify({ method: 'POST', path, headers: {}, query: {}, body: {}, status });
  fs.appendFileSync(record, ['a', 'b'].map((word) => line('/' + word, Number(status))).join('\\n') + '\\n');
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(out + '/result.json', JSON.stringify({ steps: [], site: url, stopped: null, sent_at_end: { ok: sent === 'yes', ms: 1, error: sent === 'yes' ? null : 'timed out' } }));
  process.exitCode = sent === 'yes' ? 0 : 1;
`;

const node = (source, ...args) => ({ file: process.execPath, args: ['-e', source, ...args] });

function programs({ web = 'a b', ours = 'a b', webStep = '', server = SERVER, flowServer = server, webClient = CLIENT, pause = 0, windowStatus = 200, windowSent = 'yes', ourClient = CLIENT } = {}) {
  return {
    mock: ({ name }) => node(name === 'small' ? flowServer : server),
    window: ({ out, url, record }) => node(WINDOW, out, record, windowStatus, windowSent, url),
    web: ({ out, kept, language }) => ({ ...node(webClient, out, kept, web, webStep, pause), env: { SEEN_LANGUAGE: language } }),
    ours: ({ out, kept }) => node(ourClient, out, kept, ours),
  };
}

async function compared(options) {
  const out = mkdtempSync(join(tmpdir(), 'wire-parity-run-'));
  options.before?.(out);
  const flows = [{ name: 'small', covers: 'a test', runs: ['flow.json'], ...options.flow }];
  const printed = [];
  const code = await compareFlows({ flows, allowFor: () => options.allow ?? [], out, programs: programs(options), print: (line) => printed.push(line) }).catch((error) => {
    removed(out);
    throw error;
  });
  const read = (file) => JSON.parse(readFileSync(join(out, file), 'utf8'));
  return { code, printed: printed.join('\n'), out, read };
}

const removed = (directory) => rmSync(directory, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });

const serverIsGone = (site) => {
  assert.throws(() => process.kill(Number(site.split('/').at(-1)), 0), { code: 'ESRCH' });
};

test('clients that send the same leave no difference open, and each has a server of its own', async () => {
  const { code, printed, out, read } = await compared({});
  assert.equal(code, 0);
  assert.match(printed, /^small +ok +0 open/m);
  const [web, ours] = [read('small/web/1/result.json'), read('small/ours/1/result.json')];
  assert.notEqual(web.site, ours.site);
  serverIsGone(web.site);
  serverIsGone(ours.site);
  assert.equal(web.language, 'fr-CA', 'the browser gets the language our client registered with');
  removed(out);
});

test('a request that only one client sends is open until the allow list accepts it', async () => {
  const open = await compared({ ours: 'a b c' });
  assert.equal(open.code, 1);
  assert.match(open.printed, /^small +differs +1 open/m);
  assert.match(readFileSync(join(open.out, 'small/wirediff.txt'), 'utf8'), /only_right.*\n?/);
  const accepted = await compared({ ours: 'a b c', allow: [{ endpoint: 'POST /c', reason: 'known' }] });
  assert.equal(accepted.code, 0);
  assert.match(accepted.printed, /^small +ok +0 open, 1 accepted/m);
  removed(open.out);
  removed(accepted.out);
});

test('an entry of the allow list that no flow needed is named', async () => {
  const { printed, out } = await compared({ allow: [{ endpoint: 'POST /gone', reason: 'was different once' }] });
  assert.match(printed, /accepted nothing.*POST \/gone/);
  removed(out);
});

test('the reports that an earlier run left for other flows are named', async () => {
  const before = (out) => {
    for (const name of ['older', 'small', 'language']) mkdirSync(join(out, name, 'web'), { recursive: true });
    mkdirSync(join(out, 'pictures'));
  };
  const { printed, out, read } = await compared({ before });
  assert.match(printed, /^not run this time, so the reports are from an earlier run: older$/m);
  assert.deepEqual(read('wire-parity.json').earlier, ['older']);
  removed(out);
  const fresh = await compared({});
  assert.doesNotMatch(fresh.printed, /earlier run/);
  assert.deepEqual(fresh.read('wire-parity.json').earlier, []);
  removed(fresh.out);
});

test('a second run starts with what the first one kept, and only the last one is compared', async () => {
  const { code, out, read } = await compared({ flow: { runs: ['first.json', 'second.json'] } });
  assert.equal(code, 0);
  const paths = readFileSync(join(out, 'small/web/2/requests.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(paths.at(-1).body, { count: 1 });
  assert.equal(read('small/web/1/result.json').site, read('small/web/2/result.json').site, 'both runs talk to one server');
  assert.equal(existsSync(join(out, 'kept')), false, 'what the clients keep is gone at the end');
  removed(out);
});

test('a flow with a step that failed has no result, and its servers are gone', async () => {
  const { code, printed, out, read } = await compared({ webStep: 'no name' });
  assert.equal(code, 2);
  assert.match(printed, /^small +failed +web, run 1: step 1 \(event\) failed: no name/m);
  serverIsGone(read('small/web/1/result.json').site);
  removed(out);
});

test('a flow whose server ended before the clients did has no result', async () => {
  const dying = "console.log('url  http://mock/' + process.pid); setTimeout(() => process.exit(3), 50)";
  const { code, printed, out } = await compared({ flowServer: dying, pause: 400 });
  assert.equal(code, 2);
  assert.match(printed, /^small +failed +web: the mock server ended with code 3 before the flow did/m);
  removed(out);
});

test('a flow in which a client sent nothing has no result', async () => {
  const { code, printed, out } = await compared({ webClient: SILENT });
  assert.equal(code, 2);
  assert.match(printed, /^small +failed +Web SDK: no request of the SDK/m);
  removed(out);
});

/** A web client that sends nothing in its second run. */
const QUIET_LATER = SILENT.replace("''", `out.endsWith('2') ? '' : '{"method":"POST","path":"/a","headers":{},"query":{},"body":{},"status":200}'`);

test('a client that sent in an earlier run may send nothing in the last one, and what the other sends is open', async () => {
  const runs = ['first.json', 'second.json'];
  const later = await compared({ flow: { runs }, webClient: QUIET_LATER });
  assert.equal(later.code, 1, later.printed);
  assert.match(later.printed, /^small +differs +\d+ open/m);
  const never = await compared({ flow: { runs }, webClient: SILENT });
  assert.equal(never.code, 2);
  assert.match(never.printed, /^small +failed +Web SDK: no request of the SDK/m);
  const accepted = await compared({ flow: { runs }, webClient: QUIET_LATER, allow: [{ endpoint: '*', reason: 'known' }] });
  assert.equal(accepted.code, 2, 'nothing was compared, so nothing is equal');
  for (const { out } of [later, never, accepted]) removed(out);
});

/** A client that sends nothing in its second run. */
const SENDS_ONCE = CLIENT.replace("'/requests.jsonl', ", "'/requests.jsonl', out.endsWith('2') ? '' : ");

test('two clients that sent in an earlier run and send nothing in the last one do the same', async () => {
  const { code, printed, out } = await compared({ flow: { runs: ['first.json', 'second.json'] }, webClient: SENDS_ONCE, ourClient: SENDS_ONCE });
  assert.equal(code, 0, printed);
  assert.match(printed, /^small +ok +0 open/m);
  removed(out);
});

/** A web client that sends just what the client with a window sends. */
const PLAIN = SILENT.replace("''", "['a', 'b'].map((word) => JSON.stringify({ method: 'POST', path: '/' + word, headers: {}, query: {}, body: {}, status: 200 })).join('\\n')");

test('a flow with a window runs the client that draws the scene and compares what its server recorded', async () => {
  const { code, printed, out, read } = await compared({ flow: { window: true }, webClient: PLAIN });
  assert.equal(code, 0, printed);
  assert.match(printed, /^small +ok +0 open/m);
  assert.match(read('small/ours/1/result.json').site, /^http:\/\/mock\//);
  assert.equal(readFileSync(join(out, 'small/ours/1/requests.jsonl'), 'utf8').trim().split('\n').length, 2);
  removed(out);
});

test('a flow with a window whose requests were refused or not all sent has no result', async () => {
  const refused = await compared({ flow: { window: true }, webClient: PLAIN, windowStatus: 400 });
  assert.equal(refused.code, 2);
  assert.match(refused.printed, /^small +failed +ours, run 1: POST \/a got 400, and 1 more/m);
  const unsent = await compared({ flow: { window: true }, webClient: PLAIN, windowSent: 'no' });
  assert.equal(unsent.code, 2);
  assert.match(unsent.printed, /^small +failed +ours, run 1: the SDK did not send everything: timed out/m);
  removed(refused.out);
  removed(unsent.out);
});

test('a request of the Web SDK that was refused or got no answer is an open difference', async () => {
  for (const status of [400, null]) {
    const { code, printed, out, read } = await compared({ flow: { window: true }, webClient: PLAIN.replace('status: 200', `status: ${status}`) });
    assert.equal(code, 1, printed);
    assert.match(printed, /^small +differs +2 open/m);
    const [{ part, left, right }] = read('small/wirediff.json').differences;
    assert.deepEqual({ part, left, right }, { part: 'status', left: status, right: 200 });
    removed(out);
  }
});

test('a server that does not start ends the tool with its words', async () => {
  await assert.rejects(compared({ server: "console.error('no such scene'); process.exit(1)" }), /no such scene/);
});

const tool = (...args) => spawnSync(process.execPath, [TOOL, ...args], { encoding: 'utf8' });

test('the tool lists its flows with what each covers, and which are left out and why', () => {
  const { status, stdout } = tool('--list');
  assert.equal(status, 0);
  assert.match(stdout, /^desktop +/m);
  assert.match(stdout, /^later-start .*\n +left out: /m);
});

test('the tool refuses a directory with files that are not its own', () => {
  const out = mkdtempSync(join(tmpdir(), 'wire-parity-out-'));
  mkdirSync(join(out, 'desktop'));
  writeFileSync(join(out, 'desktop', 'letter.txt'), 'mine');
  const { status, stderr } = tool('--out', out, '--live-check', 'x', '--mock-server', 'y');
  assert.equal(status, 2);
  assert.match(stderr, /holds files that are not an output of this tool/);
  assert.equal(readFileSync(join(out, 'desktop', 'letter.txt'), 'utf8'), 'mine');
  removed(out);
});

test('wrong arguments end with code 2 and the usage', () => {
  const { status, stderr } = tool('--out');
  assert.equal(status, 2);
  assert.match(stderr, /--out needs a value[\s\S]*usage: node wire-parity.mjs/);
});
