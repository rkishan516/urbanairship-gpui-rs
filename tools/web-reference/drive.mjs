#!/usr/bin/env node
// Runs the real Airship Web SDK in headless Microsoft Edge and records what it sends and shows.

import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import { dirname, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { pathToFileURL } from 'node:url';
import { endBrowserOf, launchEdge } from './lib/cdp.mjs';
import { loadFlow, sdkOptions } from './lib/flow.mjs';
import { harnessPage, pageLibrary, readStylesheet, SDK_OPS } from './lib/page.mjs';
import { pictureOf, readPictures } from './lib/pictures.mjs';
import { dragEvents, wheelEvent } from './lib/pointer.mjs';
import { Recorder, redactor } from './lib/recording.mjs';

export const USAGE = `usage: node drive.mjs --flow FILE --out DIR (--mock URL | --live) [options]

  --flow FILE          the flow to run
  --out DIR            where the outputs go
  --mock URL           answer the SDK's API requests from the mock server at URL
  --live               let every request through and only record it
  --site eu|us         which SDK script to load when the flow's site is a mock URL (default eu)
  --origin URL         the origin of the page (default http://localhost:8080); a path, a query
                       and a fragment in it are where the page is loaded
  --background COLOR   the page background (default #1f2329)
  --font FAMILY,SIZE   the font of the page's body (default: the browser's own, Times New Roman 16
                       on Windows); scene_shot has the same option
  --host-css FILE      a stylesheet for the page, as an app that hosts the SDK has one
  --html-attr NAME=V   an attribute for the page's html element (may be repeated)
  --embedded ID,WxH    a place of this size in the top left corner of the page, where the SDK shows
                       the embedded scenes of this embedded id
  --viewport WxH       the viewport in CSS pixels (default 480x640)
  --color-scheme S     light or dark, what prefers-color-scheme answers (default light)
  --language TAG       the browser's only language, like en-US (default: what the system is set to)
  --allow-host HOST    in a mock run, let requests to this host through (may be repeated)
  --picture URL=FILE   in a mock run, answer this address with the picture in FILE (may be repeated)
  --push-worker FILE   the script to serve at /push-worker.js (default: a 404)
  --notifications S    granted, denied or prompt, the page's permission to show notifications
                       (default: what the headless browser says)
  --sdk-options JSON   merged over the options the SDK is created with
  --step-timeout MS    how long one step may take (default 30000)
  --pending-after MS   go on when an SDK call's promise has not settled by then (default 5000)
  --profile DIR        keep the browser profile in DIR (default: a new one under <out>, removed at the end,
                       but not when something kills this program)
  --hide-urls          keep only the scheme of each address under "opened" in result.json
  --strict             exit with 1 when any step failed, not only a required one
`;

/** Where the SDK script comes from, per site. */
export const SCRIPT_HOSTS = { eu: 'aswpsdkeu.com', us: 'aswpsdkus.com' };
const SCRIPT_PATH = '/notify/v2/ua-sdk.min.js';
const WORKER_PATH = '/push-worker.js';

/**
 * Hosts of Airship's API. In a mock run a request to one of them is answered by the mock server.
 * The Web SDK was seen to use the first one for site eu. The others are the second site and the
 * hosts that remote data names for the mobile SDKs.
 */
export const API_HOSTS = new Set([
  'aswpapieu.com',
  'aswpapius.com',
  'device-api.asnapieu.com',
  'device-api.urbanairship.com',
  'combine.asnapieu.com',
  'combine.urbanairship.com',
  'remote-data.asnapieu.com',
  'remote-data.urbanairship.com',
  'wallet-api.asnapieu.com',
  'wallet-api.urbanairship.com',
  'go.airship.eu',
  'go.urbanairship.com',
]);

const KEY_EVENTS = {
  Escape: { key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 },
  Enter: { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' },
  Tab: { key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 },
  ArrowLeft: { key: 'ArrowLeft', code: 'ArrowLeft', windowsVirtualKeyCode: 37 },
  ArrowRight: { key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39 },
  Space: { key: ' ', code: 'Space', windowsVirtualKeyCode: 32, text: ' ' },
};

const BOTH_STAGES = [
  { urlPattern: '*', requestStage: 'Request' },
  { urlPattern: '*', requestStage: 'Response' },
];
const AUTO_ATTACH = { autoAttach: true, waitForDebuggerOnStart: true, flatten: true };
// A body above this size is recorded as its length and hash, so that a picture does not fill the file.
const LARGEST_RECORDED_BODY = 256 * 1024;
const SETTLE_LIMIT_MS = 3000;
const TARGET_WAIT_MS = 3000;
// The SDK sends what it has queued within a second, so a run ends after it was quiet for longer.
const END_QUIET_MS = 1500;
const END_QUIET_LIMIT_MS = 8000;

class UsageError extends Error {}

export function parseArguments(argv) {
  const options = {
    site: undefined,
    origin: 'http://localhost:8080',
    page: '/',
    background: '#1f2329',
    htmlAttributes: {},
    viewport: { width: 480, height: 640 },
    colorScheme: 'light',
    allowHosts: [],
    pictures: [],
    sdkOptions: {},
    stepTimeout: 30000,
    pendingAfter: 5000,
    live: false,
    hideUrls: false,
    strict: false,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const value = () => {
      index += 1;
      if (argv[index] === undefined) throw new UsageError(`${flag} needs a value`);
      return argv[index];
    };
    switch (flag) {
      case '--flow':
        options.flow = value();
        break;
      case '--out':
        options.out = value();
        break;
      case '--mock':
        options.mock = value();
        break;
      case '--live':
        options.live = true;
        break;
      case '--site':
        options.site = value();
        if (!(options.site in SCRIPT_HOSTS)) throw new UsageError('--site is eu or us');
        break;
      case '--origin':
        options.origin = value();
        break;
      case '--background':
        options.background = value();
        break;
      case '--font': {
        const match = value().match(/^(.+),(\d+(?:\.\d+)?)$/s);
        if (!match || !(Number(match[2]) > 0)) throw new UsageError('--font looks like Segoe UI,16');
        options.font = { family: match[1], size: Number(match[2]) };
        break;
      }
      case '--host-css':
        options.hostCss = value();
        break;
      case '--html-attr': {
        const match = value().match(/^([a-z][\w:.-]*)=(.*)$/is);
        if (!match) throw new UsageError('--html-attr looks like NAME=VALUE');
        options.htmlAttributes[match[1].toLowerCase()] = match[2];
        break;
      }
      case '--embedded': {
        const match = value().match(/^(.+),([1-9]\d*)x([1-9]\d*)$/s);
        if (!match) throw new UsageError('--embedded looks like ID,480x200');
        options.embedded = { id: match[1], width: Number(match[2]), height: Number(match[3]) };
        break;
      }
      case '--viewport': {
        const match = value().match(/^(\d+)x(\d+)$/);
        if (!match) throw new UsageError('--viewport looks like 480x640');
        options.viewport = { width: Number(match[1]), height: Number(match[2]) };
        break;
      }
      case '--color-scheme':
        options.colorScheme = value();
        if (!['light', 'dark'].includes(options.colorScheme)) throw new UsageError('--color-scheme is light or dark');
        break;
      case '--language':
        options.language = value();
        if (!/^[a-z]{2,3}(-[a-z0-9]+)*$/i.test(options.language)) throw new UsageError('--language looks like en-US');
        break;
      case '--allow-host':
        options.allowHosts.push(value().toLowerCase());
        break;
      case '--picture': {
        const picture = pictureOf(value());
        if (!picture) throw new UsageError('--picture looks like https://pictures.example/a.png=a.png');
        if (options.pictures.some(({ url }) => url === picture.url)) throw new UsageError(`--picture names two pictures for ${picture.url}`);
        options.pictures.push(picture);
        break;
      }
      case '--push-worker':
        options.pushWorker = value();
        break;
      case '--notifications':
        options.notifications = value();
        if (!['granted', 'denied', 'prompt'].includes(options.notifications)) throw new UsageError('--notifications is granted, denied or prompt');
        break;
      case '--sdk-options':
        try {
          options.sdkOptions = JSON.parse(value());
        } catch (error) {
          throw new UsageError(`--sdk-options is not JSON: ${error.message}`);
        }
        break;
      case '--step-timeout':
        options.stepTimeout = Number(value());
        if (!(options.stepTimeout > 0)) throw new UsageError('--step-timeout is a number of milliseconds');
        break;
      case '--pending-after':
        options.pendingAfter = Number(value());
        if (!(options.pendingAfter > 0)) throw new UsageError('--pending-after is a number of milliseconds');
        break;
      case '--profile':
        options.profile = value();
        break;
      case '--hide-urls':
        options.hideUrls = true;
        break;
      case '--strict':
        options.strict = true;
        break;
      case '--help':
      case '-h':
        options.help = true;
        break;
      default:
        throw new UsageError(`unknown argument ${flag}`);
    }
  }
  if (options.help) return options;
  if (!options.flow) throw new UsageError('--flow is missing');
  if (!options.out) throw new UsageError('--out is missing');
  if (options.mock && options.live) throw new UsageError('--mock and --live exclude each other');
  if (options.live && options.pictures.length > 0) throw new UsageError('--picture does not go with --live, which changes no answer');
  for (const name of ['origin', 'mock']) {
    if (options[name] === undefined) continue;
    let url;
    try {
      url = new URL(options[name]);
    } catch {
      throw new UsageError(`--${name} is not a URL`);
    }
    if (!['http:', 'https:'].includes(url.protocol)) throw new UsageError(`--${name} is not an http URL`);
    options[name] = url.origin;
    if (name === 'origin') options.page = `${url.pathname}${url.search}${url.hash}`;
  }
  for (const host of options.allowHosts) {
    if (API_HOSTS.has(host)) throw new UsageError(`--allow-host ${host}: a mock run never reaches Airship's API`);
  }
  return options;
}

/**
 * Decides what the run talks to: the mock server or Airship, and which site's script.
 * Throws when the flow and the arguments leave that open, because a run that guesses could send a
 * real app key somewhere it should not go.
 */
export function chooseTargets(options, config) {
  const siteIsUrl = !(config.site in SCRIPT_HOSTS);
  if (options.live) {
    if (siteIsUrl) throw new UsageError('--live needs a flow whose site is eu or us');
    return { mode: 'live', mock: null, site: config.site };
  }
  const mock = options.mock ?? (siteIsUrl ? new URL(config.site).origin : undefined);
  if (!mock) {
    throw new UsageError('the flow names a real site. Pass --mock URL to answer it from the mock server, or --live');
  }
  return { mode: 'mock', mock, site: siteIsUrl ? (options.site ?? 'eu') : config.site };
}

/** What the browser is started with besides the arguments of every run. */
export function browserArguments({ origin, language }) {
  const host = new URL(origin).hostname;
  const args = [];
  // A page on plain http is a secure context only on localhost. The SDK needs one for its storage
  // and its service worker, so any other http origin is declared trustworthy.
  if (origin.startsWith('http:') && host !== 'localhost' && !host.endsWith('.localhost') && host !== '127.0.0.1') {
    args.push(`--unsafely-treat-insecure-origin-as-secure=${origin}`);
  }
  // The first one sets the locale of `Intl`, which the SDK reads its country from. With it alone
  // the page still sees the languages of the system as well.
  if (language) args.push(`--lang=${language}`, `--accept-lang=${language}`);
  return args;
}

/**
 * Edge puts the regional format of Windows in the place of the page's language when both are the
 * same language: with `en-US` on a system set to India the locale of `Intl` is `en-IN`, and the SDK
 * reads its country from there. 2 is "never share", and no switch says the same.
 */
export function keepRegionFromPage(profileDir) {
  const file = join(profileDir, 'Default', 'Preferences');
  const preferences = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {};
  preferences.edge = { ...preferences.edge, os_region_locale: { ...preferences.edge?.os_region_locale, share_pref: 2 } };
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify(preferences));
}

/** Whether the page has sent nothing for `ms`. Silence from before `from` does not count. */
export function quietFor(ms, { open, lastStart, from = 0, now = Date.now() }) {
  return open === 0 && now - Math.max(lastStart, from) >= ms;
}

/** What `--hide-urls` keeps of an address: `https` or `mailto`, and `null` for one that names no scheme. */
export function schemeOf(url) {
  return URL.canParse(url) ? new URL(url).protocol.slice(0, -1) : null;
}

/** What happens to a request. Pure, so that the rule that keeps a mock run off the network is tested. */
export function routeOf({ method, url, headers }, targets) {
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    return 'blocked';
  }
  if (!['http:', 'https:'].includes(parsed.protocol)) return 'internal';
  if (parsed.origin === targets.origin) return 'page';
  const host = parsed.hostname.toLowerCase();
  if (host === targets.scriptHost) {
    if (targets.mode === 'live') return 'script';
    return ['GET', 'HEAD'].includes(method) && parsed.protocol === 'https:' ? 'script' : 'blocked';
  }
  if (targets.mode === 'live') return API_HOSTS.has(host) ? 'api' : 'other';
  const toMock = parsed.origin === targets.mock;
  if (toMock || API_HOSTS.has(host)) {
    const names = Object.keys(headers ?? {}).map((name) => name.toLowerCase());
    if (method === 'OPTIONS' && names.includes('access-control-request-method')) return 'preflight';
    return toMock ? 'mock' : 'api';
  }
  if (method === 'GET' && targets.pictures?.has(url)) return 'picture';
  if (targets.allowHosts.includes(host)) return 'allowed';
  return 'blocked';
}

function forward(mock, { method, url, headers, body }) {
  const target = new URL(new URL(url).pathname + new URL(url).search, mock);
  const sent = {};
  for (const [name, value] of Object.entries(headers)) {
    if (!['host', 'content-length', 'connection'].includes(name.toLowerCase())) sent[name] = value;
  }
  if (body && body.length > 0) sent['content-length'] = String(body.length);
  const client = target.protocol === 'https:' ? https : http;
  return new Promise((done, failed) => {
    const request = client.request(target, { method, headers: sent }, (response) => {
      const chunks = [];
      response.on('data', (chunk) => chunks.push(chunk));
      response.on('end', () => done({ status: response.statusCode, headers: response.headers, body: Buffer.concat(chunks) }));
      response.on('error', failed);
    });
    request.setTimeout(30000, () => request.destroy(new Error('the mock server did not answer within 30 seconds')));
    request.on('error', failed);
    if (body && body.length > 0) request.write(body);
    request.end();
  });
}

const PROFILE_PREFIX = '.edge-profile-';
const PROFILE_STAYS = 'The next run into this directory removes it';

/**
 * Removes a browser profile and says whether it is gone. Windows goes on holding the files of an
 * Edge that was just ended, for minutes on a busy machine, so this gives up after `withinMs`.
 */
async function removeProfile(directory, withinMs) {
  for (const deadline = Date.now() + withinMs; ; ) {
    try {
      rmSync(directory, { recursive: true, force: true });
      return true;
    } catch {
      if (Date.now() >= deadline) return false;
      await sleep(250);
    }
  }
}

/** Removes the profiles that earlier runs into `out` had to leave behind. */
async function removeOldProfiles(out) {
  for (const entry of readdirSync(out, { withFileTypes: true })) {
    if (entry.isDirectory() && entry.name.startsWith(PROFILE_PREFIX)) await removeProfile(join(out, entry.name), 0);
  }
}

/** The names that a picture can have. */
const SHOT_NAME = /^[A-Za-z0-9._-]+$/;
const RUN_FILES = ['requests.jsonl', 'console.jsonl', 'harness.log', 'result.json'];

/** The files that a step `shot` of this name writes. */
function shotFiles(name) {
  return { png: `${name}.png`, tree: `tree-${name}.json`, dom: `dom-${name}.txt` };
}

/**
 * Removes what an earlier run wrote into the directory, which would pass for the outputs of this
 * run. The shots of that run are the ones its result lists and the ones that have a tree. Every
 * other file stays.
 */
function removeOldOutputs(out) {
  if (!existsSync(out)) return;
  // The result goes last, so that a run that stops in between can be repeated.
  const names = readdirSync(out).flatMap((file) => /^tree-(.+)\.json$/.exec(file)?.[1] ?? []);
  try {
    const { shots } = JSON.parse(readFileSync(join(out, 'result.json'), 'utf8'));
    names.push(...shots.map((shot) => shot.name));
  } catch {
    // There was no run, or it ended before it wrote its result.
  }
  for (const file of [...names.filter((name) => SHOT_NAME.test(name)).flatMap((name) => Object.values(shotFiles(name))), ...RUN_FILES]) {
    rmSync(join(out, file), { force: true });
  }
}

function pngSize(bytes) {
  return { width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
}

function firstLine(text) {
  return String(text ?? '').split('\n')[0].slice(0, 500);
}

async function run(options) {
  const out = resolve(options.out);
  removeOldOutputs(out);
  const env = process.env;
  const flow = loadFlow(options.flow, env);
  const hostCss = options.hostCss === undefined ? '' : readStylesheet(options.hostCss);
  const pictures = readPictures(options.pictures);
  const targets = { ...chooseTargets(options, flow.config), origin: options.origin, allowHosts: options.allowHosts, pictures };
  targets.scriptHost = SCRIPT_HOSTS[targets.site];
  const scriptUrl = `https://${targets.scriptHost}${SCRIPT_PATH}`;
  const { width, height } = options.viewport;
  mkdirSync(out, { recursive: true });
  const redact = redactor(flow.config.token);
  const startedAt = Date.now();
  const since = () => Date.now() - startedAt;
  const recorder = new Recorder({ file: join(out, 'requests.jsonl'), recorder: 'web', redact, startedAt });
  const consoleFile = join(out, 'console.jsonl');
  writeFileSync(consoleFile, '');
  const report = {
    flow: flow.name,
    runner: 'web',
    steps: [],
    saved: {},
    delegate_calls: [],
    opened: [],
    mode: targets.mode,
    site: targets.site,
    script_url: scriptUrl,
    sdk_script: null,
    origin: options.origin,
    page: options.page,
    viewport: { w: width, h: height },
    background: options.background,
    font: options.font ?? null,
    host_css: options.hostCss ?? null,
    html_attributes: options.htmlAttributes,
    embedded: options.embedded ?? null,
    color_scheme: options.colorScheme,
    language: options.language ?? null,
    sdk_options: sdkOptions(flow.config, options.sdkOptions),
    pictures: options.pictures.map((picture) => ({ ...picture, asked: 0 })),
    blocked: [],
    web_sockets: [],
    shots: [],
    storage: null,
    harness_errors: [],
    end: null,
    profile_left: null,
    error: null,
  };
  let closing = false;
  const problem = (where, error) => {
    // A request that the end of the run cuts off is not a fault of the harness.
    if (!closing) report.harness_errors.push({ t_ms: since(), where, error: firstLine(error?.message ?? error) });
  };
  const recordOpened = (url, target) => {
    report.opened.push({ t_ms: since(), url: options.hideUrls ? schemeOf(url) : url, target });
  };
  const logConsole = (entry) => appendFileSync(consoleFile, `${redact.line({ t_ms: since(), ...entry })}\n`);
  const traceFile = join(out, 'harness.log');
  writeFileSync(traceFile, '');
  const trace = (text) => appendFileSync(traceFile, `${redact.text(`${String(since()).padStart(6)} ${text}`)}\n`);

  const { background, font, htmlAttributes, embedded } = options;
  const page = harnessPage({ scriptUrl, options: report.sdk_options, background, font, hostCss, htmlAttributes, embedded });
  const served = new Map();
  if (options.pushWorker !== undefined) served.set(WORKER_PATH, { type: 'text/javascript', body: readFileSync(options.pushWorker), omitted: 'push worker' });
  served.set(new URL(options.page, options.origin).pathname, { type: 'text/html', body: Buffer.from(page), omitted: 'harness page' });
  // Each run gets a profile of its own name: the one of the run before may still be held.
  await removeOldProfiles(out);
  const profileDir = resolve(options.profile ?? join(out, `${PROFILE_PREFIX}${process.pid}-${startedAt}`));
  const open = [targets.scriptHost, ...options.allowHosts];
  if (targets.mock) open.push(new URL(targets.mock).hostname);
  if (options.language) keepRegionFromPage(profileDir);
  let edge = null;
  // Ends the browser, also one that is still starting, and says whether its profile is gone.
  endRun = async () => {
    if (edge) await edge.stop().catch((error) => report.harness_errors.push({ t_ms: since(), where: 'stopping Edge', error: firstLine(error.message) }));
    else endBrowserOf(profileDir);
    return Boolean(options.profile) || removeProfile(profileDir, 3000);
  };
  edge = await launchEdge({
    profileDir,
    width,
    height,
    // The second lock on a mock run: a request that slipped past the interception finds no address.
    resolverRules: targets.mode === 'mock' ? ['MAP * ~NOTFOUND', ...open.map((host) => `EXCLUDE ${host}`)].join(', ') : undefined,
    extraArgs: browserArguments(options),
  });
  const cdp = edge.connection;

  const inFlight = new Map();
  let lastStart = Date.now();
  const sessions = new Map();
  const attached = new Set();
  let pageTarget;
  let pageSession;
  const send = (method, params) => cdp.send(method, params, pageSession);

  const corsFor = (request) => {
    const header = (name) => Object.entries(request.headers).find(([key]) => key.toLowerCase() === name)?.[1];
    return [
      { name: 'access-control-allow-origin', value: header('origin') ?? options.origin },
      { name: 'access-control-allow-credentials', value: 'true' },
      { name: 'access-control-allow-headers', value: header('access-control-request-headers') ?? '*' },
      { name: 'access-control-allow-methods', value: 'GET, POST, PUT, PATCH, DELETE, OPTIONS' },
      { name: 'vary', value: 'Origin' },
    ];
  };

  const bodyOf = async (params, sessionId) => {
    const { request } = params;
    if (request.postDataEntries?.length) {
      return Buffer.concat(request.postDataEntries.map((entry) => Buffer.from(entry.bytes ?? '', 'base64')));
    }
    if (request.postData !== undefined) return Buffer.from(request.postData, 'utf8');
    if (request.hasPostData) {
      const { postData } = await cdp.send('Fetch.getRequestPostData', { requestId: params.requestId }, sessionId);
      return Buffer.from(postData, 'utf8');
    }
    return null;
  };

  const summarised = (body, what) => ({
    omitted: what,
    bytes: body.length,
    sha256: createHash('sha256').update(body).digest('hex'),
  });

  const onResponseStage = async (params, sessionId, key) => {
    const entry = inFlight.get(key);
    let body = null;
    if (params.responseStatusCode !== undefined && ![301, 302, 303, 307, 308].includes(params.responseStatusCode)) {
      try {
        const got = await cdp.send('Fetch.getResponseBody', { requestId: params.requestId }, sessionId);
        body = Buffer.from(got.body, got.base64Encoded ? 'base64' : 'utf8');
      } catch (error) {
        problem(`reading the answer of ${params.request.url}`, error);
      }
    }
    if (entry) {
      let replaceBody;
      // Airship's script is proprietary, so a recording holds its size and hash, never its text.
      if (entry.kind === 'script' && body) {
        replaceBody = summarised(body, 'sdk script');
        if (new URL(params.request.url).pathname === SCRIPT_PATH) report.sdk_script = { url: params.request.url, ...replaceBody };
      } else if (body && body.length > LARGEST_RECORDED_BODY) {
        replaceBody = summarised(body, 'large body');
      }
      recorder.finish(entry.seq, {
        status: params.responseStatusCode ?? null,
        headers: params.responseHeaders ?? [],
        body,
        replaceBody,
        extra: params.responseErrorReason ? { error: params.responseErrorReason } : {},
      });
      inFlight.delete(key);
    } else {
      problem(`an answer for ${params.request.url}`, 'no request was recorded for it');
    }
    await cdp.send('Fetch.continueResponse', { requestId: params.requestId }, sessionId);
  };

  const onPaused = async (params, sessionId) => {
    const key = `${sessionId}:${params.requestId}`;
    if (params.responseStatusCode !== undefined || params.responseErrorReason !== undefined) {
      await onResponseStage(params, sessionId, key);
      return;
    }
    const { request } = params;
    const kind = routeOf(request, targets);
    const noted = () => trace(`${kind} ${request.method} ${request.url}`);
    const reply = (method, extra = {}) => cdp.send(method, { requestId: params.requestId, ...extra }, sessionId);
    if (kind === 'internal') {
      noted();
      await reply('Fetch.continueRequest');
      return;
    }
    lastStart = Date.now();
    const body = await bodyOf(params, sessionId);
    const seq = recorder.begin(
      { method: request.method, url: request.url, headers: request.headers, body },
      { kind, resource: params.resourceType ?? null },
    );
    // The recorder has now seen the ids of contacts in the request, which the log must not tell.
    noted();
    inFlight.set(key, { seq, kind, started: Date.now() });
    const settle = (answer) => {
      recorder.finish(seq, answer);
      inFlight.delete(key);
    };
    switch (kind) {
      case 'page': {
        const found = served.get(new URL(request.url).pathname);
        const status = found ? 200 : 404;
        const headers = [{ name: 'content-type', value: `${found?.type ?? 'text/html'}; charset=utf-8` }];
        await reply('Fetch.fulfillRequest', { responseCode: status, responseHeaders: headers, body: found?.body.toString('base64') ?? '' });
        settle({ status, headers, body: null, replaceBody: found ? { omitted: found.omitted } : null });
        return;
      }
      case 'preflight': {
        const headers = corsFor(request);
        await reply('Fetch.fulfillRequest', { responseCode: 204, responseHeaders: headers });
        settle({ status: 204, headers });
        return;
      }
      case 'api':
      case 'mock': {
        if (targets.mode === 'live') {
          await reply('Fetch.continueRequest');
          return;
        }
        let answer;
        try {
          answer = await forward(targets.mock, { method: request.method, url: request.url, headers: request.headers, body });
        } catch (error) {
          problem(`sending ${request.method} ${new URL(request.url).pathname} to the mock`, error);
          await reply('Fetch.failRequest', { errorReason: 'ConnectionRefused' });
          settle({ extra: { error: firstLine(error.message) } });
          return;
        }
        const own = Object.entries(answer.headers)
          .filter(([name]) => !name.startsWith('access-control-') && !['content-length', 'transfer-encoding', 'connection', 'keep-alive'].includes(name))
          .flatMap(([name, value]) => (Array.isArray(value) ? value : [value]).map((each) => ({ name, value: String(each) })));
        const cors = [...corsFor(request), { name: 'access-control-expose-headers', value: Object.keys(answer.headers).join(', ') }];
        await reply('Fetch.fulfillRequest', {
          responseCode: answer.status,
          responseHeaders: [...own, ...cors],
          body: answer.body.toString('base64'),
        });
        settle({ status: answer.status, headers: answer.headers, body: answer.body });
        return;
      }
      case 'picture': {
        const { type, body: picture } = pictures.get(request.url);
        report.pictures.find(({ url }) => url === request.url).asked += 1;
        const headers = [{ name: 'content-type', value: type }, ...corsFor(request)];
        await reply('Fetch.fulfillRequest', { responseCode: 200, responseHeaders: headers, body: picture.toString('base64') });
        settle({ status: 200, headers, body: null, replaceBody: summarised(picture, 'picture from disk') });
        return;
      }
      case 'blocked': {
        report.blocked.push({ seq, method: request.method, url: request.url, resource: params.resourceType ?? null });
        await reply('Fetch.failRequest', { errorReason: 'BlockedByClient' });
        settle({ extra: { error: 'blocked by the harness' } });
        return;
      }
      default:
        // script, allowed, and everything of a live run: the answer is recorded at the response stage.
        await reply('Fetch.continueRequest');
    }
  };

  const consoleText = (args) =>
    args
      .map((arg) => {
        if (arg.type === 'string') return arg.value;
        if ('value' in arg) return JSON.stringify(arg.value);
        if (arg.preview?.properties) {
          const members = arg.preview.properties.map((property) => `${property.name}: ${property.value}`).join(', ');
          return `${arg.description ?? arg.className ?? 'object'} {${members}}`;
        }
        return firstLine(arg.description ?? arg.unserializableValue ?? arg.type);
      })
      .join(' ');

  const onAttached = (params) => {
    const info = params.targetInfo;
    const child = params.sessionId;
    const resume = () => cdp.send('Runtime.runIfWaitingForDebugger', {}, child).catch(() => {});
    const leave = () => cdp.send('Target.detachFromTarget', { sessionId: child }).catch(() => {});
    if (info.url.startsWith('chrome-extension:') || info.type === 'browser') {
      resume().then(leave);
      return;
    }
    // The page is attached to by hand, and the browser then offers it and its workers a second
    // time. A target that waits does so for every session it was offered to, so the second one
    // tells it to run as well before it leaves.
    if (attached.has(info.targetId)) {
      trace(`target ${info.type} ${info.url} offered again`);
      resume().then(leave);
      return;
    }
    // The page of a web view can open a tab. In front of the harness page it would hold up the
    // pictures. The script that opened it waits until the tab runs, so the tab is resumed as well.
    if (info.type === 'page' && info.targetId !== pageTarget) {
      trace('a tab opened and is closed before it loads');
      cdp.send('Target.closeTarget', { targetId: info.targetId }).catch((error) => problem('closing a tab', error));
      resume();
      return;
    }
    attached.add(info.targetId);
    trace(`target ${info.type} ${info.url} attached${params.waitingForDebugger ? ', waiting' : ''}`);
    sessions.set(child, { target: info.targetId, type: info.type, url: info.url });
    // Nothing is awaited here. A target that waits for the debugger answers only after it was told
    // to run, and it takes the commands in the order they were sent, so its first request is
    // already intercepted.
    cdp.send('Fetch.enable', { patterns: BOTH_STAGES }, child).catch((error) => {
      problem(`intercepting the requests of a ${info.type} target`, error);
    });
    cdp.send('Runtime.enable', {}, child).catch(() => {});
    cdp.send('Page.enable', {}, child).catch(() => {});
    cdp.send('Target.setAutoAttach', AUTO_ATTACH, child).catch(() => {});
    resume();
  };

  cdp.on((method, params, sessionId) => {
    switch (method) {
      case 'Target.attachedToTarget':
        onAttached(params);
        break;
      case 'Target.detachedFromTarget':
        sessions.delete(params.sessionId);
        break;
      case 'Fetch.requestPaused':
        onPaused(params, sessionId).catch((error) => problem(`handling ${params.request?.method} ${params.request?.url}`, error));
        break;
      case 'Runtime.consoleAPICalled':
        logConsole({ source: 'console', level: params.type, text: consoleText(params.args), target: sessions.get(sessionId)?.type ?? 'page' });
        break;
      case 'Runtime.exceptionThrown': {
        const details = params.exceptionDetails;
        logConsole({
          source: 'exception',
          level: 'error',
          text: firstLine(details.exception?.description ?? details.text),
          url: details.url ?? null,
          target: sessions.get(sessionId)?.type ?? 'page',
        });
        break;
      }
      case 'Log.entryAdded':
        logConsole({ source: `log.${params.entry.source}`, level: params.entry.level, text: params.entry.text, url: params.entry.url ?? null });
        break;
      case 'Runtime.bindingCalled':
        if (params.name === '__webrefReport') {
          const call = JSON.parse(params.payload);
          if (call.opened) {
            recordOpened(call.opened.url, call.opened.target);
            break;
          }
          if (call.late !== undefined) {
            const step = report.steps[call.late];
            if (step) {
              step.settled_t_ms = since();
              step.ok = call.ok;
              step.error = call.error;
              step.note = `the promise of this call settled ${since() - step.t_ms} ms after the call`;
            }
            break;
          }
          const first = call.args?.[0];
          report.delegate_calls.push({
            t_ms: since(),
            callback: call.callback,
            message_id: first?.id ?? first?.messageId ?? first?.scheduleId ?? null,
            answer: call.answer,
            arguments: call.args,
          });
        }
        break;
      case 'Page.windowOpen':
        recordOpened(params.url, params.windowName || '_blank');
        break;
      case 'Network.webSocketCreated':
        report.web_sockets.push({ t_ms: since(), url: params.url });
        break;
      default:
    }
  });

  const evaluate = async (expression, timeoutMs = options.stepTimeout) => {
    const pending = send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    let timer;
    const late = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`no answer within ${timeoutMs} ms`)), timeoutMs);
    });
    try {
      const result = await Promise.race([pending, late]);
      if (result.exceptionDetails) {
        throw new Error(firstLine(result.exceptionDetails.exception?.description ?? result.exceptionDetails.exception?.value ?? result.exceptionDetails.text));
      }
      return result.result.value;
    } finally {
      clearTimeout(timer);
      pending.catch(() => {});
    }
  };
  const library = pageLibrary.toString();
  const inPage = (name, ...args) =>
    evaluate(`(${library})().${name}(${args.map((arg) => JSON.stringify(arg)).join(', ')})`);
  // A value the SDK gave back, as data. A function is named, never printed, since it is SDK code.
  //
  // Some calls return a promise that the SDK settles much later, for one when it has a channel.
  // Such a call was made and did not fail, so after `patienceMs` the run goes on and the page
  // reports through the binding when the promise settles after all.
  const withSdk = (body, step, index, patienceMs) =>
    evaluate(`(async () => {
      const sdk = await window.UA;
      const step = ${JSON.stringify(step)};
      const call = Promise.resolve().then(() => (${body})(sdk, step));
      const patience = ${JSON.stringify(patienceMs)};
      const waited = patience === null ? null : new Promise((done) => setTimeout(() => done({ pending: true }), patience));
      const first = await Promise.race([call.then((value) => ({ value })), ...(waited ? [waited] : [])]);
      if (first.pending) {
        const late = (ok, error) => window.__webrefReport(JSON.stringify({ late: ${JSON.stringify(index)}, ok, error }));
        call.then(() => late(true, null), (error) => late(false, String(error?.message ?? error)));
        return { pending: true };
      }
      const value = first.value;
      if (value === undefined) return { nothing: true };
      if (typeof value === 'function') return { value: '[function]' };
      try { return { value: JSON.parse(JSON.stringify(value)) }; } catch (error) { return { value: Object.prototype.toString.call(value) }; }
    })()`);
  const took = (answer, result) => {
    if (answer.pending) {
      result.pending = true;
      result.note = `the call returned a promise that had not settled after ${options.pendingAfter} ms, and the run went on`;
      return undefined;
    }
    return answer.nothing ? undefined : answer.value;
  };

  const idle = () => quietFor(500, { open: inFlight.size, lastStart });
  const until = async (timeoutMs, check, what) => {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const value = await check();
      if (value) return value;
      if (Date.now() >= deadline) throw new Error(`${what} within ${timeoutMs} ms`);
      await sleep(30);
    }
  };
  /** Waits for the transitions that will end. One that never ends does not hold a step up. */
  const motionEnds = async () => {
    const began = Date.now();
    let settled = false;
    while (!settled && Date.now() - began < SETTLE_LIMIT_MS) {
      settled = (await inPage('moving')) === 0;
      if (!settled) await sleep(30);
    }
    return { settled, ms: Date.now() - began };
  };
  /**
   * The control a step acts on. The step before may have started a page change, and the control
   * is then still sliding in. A person waits for it, and so does the step, up to `timeout_ms`.
   */
  const targetOf = async (step, find, missing) => {
    const deadline = Date.now() + (step.timeout_ms ?? TARGET_WAIT_MS);
    for (;;) {
      await motionEnds();
      const found = await find();
      if (found.found) return found;
      if (Date.now() >= deadline) throw new Error(missing(found));
      await sleep(50);
    }
  };
  const pointAt = (x, y) => send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  const mouse = async (x, y) => {
    await pointAt(x, y);
    await send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
    await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
  };

  /**
   * The fonts the browser really drew with, per computed font family of the tree. A family like
   * `sans-serif` says nothing about the glyphs on screen, and these are what a port has to match.
   */
  const drawnFonts = async (tree) => {
    const fonts = {};
    for (const node of tree.nodes) {
      if (!node.visible || !node.font_family || node.font_family in fonts || !['label', 'button'].includes(node.kind)) continue;
      const found = await send('Runtime.evaluate', { expression: `(${library})().textElement(${JSON.stringify(node.path)})`, returnByValue: false });
      if (!found.result?.objectId) continue;
      await send('DOM.getDocument', { depth: 0 });
      const { nodeId } = await send('DOM.requestNode', { objectId: found.result.objectId });
      const drawn = await send('CSS.getPlatformFontsForNode', { nodeId });
      fonts[node.font_family] = drawn.fonts.map((font) => ({ family: font.familyName, post_script_name: font.postScriptName ?? null, custom: font.isCustomFont, glyphs: font.glyphCount }));
    }
    return fonts;
  };

  const handlers = {
    wait: async (step) => {
      await sleep(step.ms);
    },
    wait_for: async (step) => {
      const timeout = step.timeout_ms ?? 10000;
      if (step.what === 'idle') {
        await until(timeout, idle, 'the SDK did not stop sending requests');
        return undefined;
      }
      if (step.what === 'scene') {
        const seen = await until(timeout, async () => ((await inPage('scene')).on_screen ? inPage('motion') : null), 'no in-app message came on screen');
        return { motion: seen, scene: await inPage('scene'), focus: await inPage('focus') };
      }
      await until(timeout, async () => !(await inPage('scene')).on_screen, 'the in-app message did not leave the screen');
      return undefined;
    },
    shot: async (step, result) => {
      if (!SHOT_NAME.test(step.name)) throw new Error(`"${step.name}" is not a name a file can have here`);
      const files = shotFiles(step.name);
      // A picture taken in the middle of a transition differs from run to run.
      const { settled, ms: settledAfter } = step.settle === false ? { settled: false, ms: 0 } : await motionEnds();
      // The scene goes on while the picture is taken. What it was before and after says whether it moved.
      const before = await inPage('tree');
      const { data } = await send('Page.captureScreenshot', { format: 'png' });
      const bytes = Buffer.from(data, 'base64');
      const size = pngSize(bytes);
      writeFileSync(join(out, files.png), bytes);
      const tree = await inPage('tree');
      const sameMoment = JSON.stringify(before) === JSON.stringify(tree);
      tree.same_moment = sameMoment;
      if (!sameMoment) result.note = 'the scene changed while the picture was taken, so the tree may be of another moment than the picture';
      tree.fonts = await drawnFonts(tree).catch((error) => {
        problem('asking which fonts were drawn', error);
        return null;
      });
      writeFileSync(join(out, files.tree), `${redact.line(tree)}\n`);
      writeFileSync(join(out, files.dom), `${redact.text(await inPage('dom'))}\n`);
      report.shots.push({
        name: step.name,
        png: files.png,
        tree: files.tree,
        nodes: tree.nodes.length,
        settled,
        settle_ms: settledAfter,
        same_moment: sameMoment,
        focus: await inPage('focus'),
      });
      if (size.width !== width || size.height !== height) {
        throw new Error(`the picture is ${size.width}x${size.height}, not the viewport's ${width}x${height}`);
      }
      return undefined;
    },
    click: async (step) => {
      if (step.at) {
        await motionEnds();
        await mouse(...step.at);
        return undefined;
      }
      const target = await targetOf(
        step,
        () => inPage('clickTarget', step.text, step.index ?? 0),
        (last) => `no control "${step.text}" (${last.count} found). On screen: ${last.controls.map((name) => `"${name}"`).join(', ') || 'none'}`,
      );
      await mouse(target.x, target.y);
      return target;
    },
    drag: async (step) => {
      const events = dragEvents(step);
      await motionEnds();
      await pointAt(events[0].x, events[0].y);
      const began = Date.now();
      let late = 0;
      for (const { at_ms, ...event } of events) {
        // Each event is due on one clock, so one that the machine delays does not push the next ones back.
        const early = at_ms - (Date.now() - began);
        if (early > 0) await sleep(early);
        late = Math.max(late, Date.now() - began - at_ms);
        await send('Input.dispatchMouseEvent', event);
      }
      return { late_ms: late };
    },
    wheel: async (step) => {
      const event = wheelEvent(step);
      await motionEnds();
      await pointAt(event.x, event.y);
      await send('Input.dispatchMouseEvent', event);
    },
    type: async (step) => {
      const target = await targetOf(
        step,
        () => inPage('fieldTarget', step.label),
        (last) => `no field "${step.label}". Fields on screen: ${JSON.stringify(last.fields)}`,
      );
      await mouse(target.x, target.y);
      await send('Input.insertText', { text: step.text });
      return target;
    },
    key: async (step) => {
      const event = KEY_EVENTS[step.key];
      await send('Input.dispatchKeyEvent', { type: event.text ? 'keyDown' : 'rawKeyDown', ...event });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', key: event.key, code: event.code, windowsVirtualKeyCode: event.windowsVirtualKeyCode });
      return { focus: await inPage('focus') };
    },
    'web.eval': async (step, result) => {
      const value = took(await withSdk(`async (sdk) => { ${step.expression} }`, {}, result.index, options.pendingAfter), result);
      if (step.save_as && value !== undefined) report.saved[step.save_as] = value;
      result.returned = value;
    },
  };
  for (const [op, call] of Object.entries(SDK_OPS)) {
    handlers[op] = async (step, result) => {
      // Nothing can go on without a channel, so `create` is waited for as long as a step may take.
      const value = took(await withSdk(call.toString(), step, result.index, op === 'create' ? null : options.pendingAfter), result);
      if (op === 'channel.id') report.saved[step.save_as] = value ?? null;
      result.returned = value;
    };
  }

  try {
    const { targetInfos } = await cdp.send('Target.getTargets');
    const target = targetInfos.find((info) => info.type === 'page');
    if (!target) throw new Error('Edge opened no page');
    pageTarget = target.targetId;
    pageSession = (await cdp.send('Target.attachToTarget', { targetId: target.targetId, flatten: true })).sessionId;
    sessions.set(pageSession, { target: target.targetId, type: 'page', url: target.url });
    attached.add(target.targetId);
    await send('Fetch.enable', { patterns: BOTH_STAGES });
    await cdp.send('Target.setAutoAttach', AUTO_ATTACH);
    await send('Target.setAutoAttach', AUTO_ATTACH);
    await send('Page.enable');
    await send('Runtime.enable');
    await send('Log.enable');
    await send('Network.enable');
    await send('DOM.enable');
    await send('CSS.enable');
    await send('Runtime.addBinding', { name: '__webrefReport' });
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    // Edge has no interface in some languages: with `--lang=en-IN` alone the locale of `Intl` is `en-GB`.
    if (options.language) await send('Emulation.setLocaleOverride', { locale: options.language.replaceAll('-', '_') });
    await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: options.colorScheme }] });
    // A headless page has no focus of its own, and a scene that takes the focus must be able to.
    await send('Emulation.setFocusEmulationEnabled', { enabled: true });
    if (options.notifications) {
      await cdp.send('Browser.setPermission', { permission: { name: 'notifications' }, setting: options.notifications, origin: options.origin });
    }
    const navigated = await send('Page.navigate', { url: `${options.origin}${options.page}` });
    if (navigated.errorText) throw new Error(`the harness page did not load: ${navigated.errorText}`);
    await evaluate('window.UA.then(() => true)', 30000).catch(async (error) => {
      const state = await evaluate('`${document.readyState}, ${window.__webref?.loader}, UA is ${typeof window.UA}, at ${location.href}`', 3000).catch((inner) => inner.message);
      throw new Error(`the SDK did not load: ${error.message} (${state})`);
    });
    // An app window has no page to go back to. Here the wheel would reach `about:blank`: a wide turn
    // to the left is the browser's gesture for the page before.
    await send('Page.resetNavigationHistory');

    let stopped = null;
    for (const [index, step] of flow.steps.entries()) {
      const result = { index, op: step.op, ok: false, ms: 0, skipped: false, error: null, note: null, t_ms: since() };
      report.steps.push(result);
      if (stopped !== null) {
        result.skipped = true;
        result.note = `not run, because required step ${stopped} failed`;
        continue;
      }
      const began = Date.now();
      try {
        const value = await handlers[step.op](step, result);
        if (value !== undefined) result.returned = value;
        result.ok = true;
      } catch (error) {
        result.error = firstLine(error.message);
        if (step.required === true || step.op === 'create') stopped = index;
      }
      result.ms = Date.now() - began;
    }
    // What the last step started belongs to the recording, whatever the flow's last step is.
    const endBegan = Date.now();
    const quiet = await until(END_QUIET_LIMIT_MS, () => quietFor(END_QUIET_MS, { open: inFlight.size, lastStart, from: endBegan }), 'not quiet').then(() => true, () => false);
    report.end = { quiet, waited_ms: Date.now() - endBegan };
    report.storage = await inPage('storage').catch((error) => ({ error: firstLine(error.message) }));
    const cookies = await cdp.send('Storage.getCookies').catch(() => ({ cookies: [] }));
    if (report.storage && !report.storage.error) {
      report.storage.browser_cookies = cookies.cookies.map((cookie) => `${cookie.domain}: ${cookie.name}`).sort();
    }
  } catch (error) {
    report.error = firstLine(error.message);
  } finally {
    closing = true;
    if (!(await endRun())) report.profile_left = profileDir;
    endRun = null;
    recorder.close();
    report.requests = recorder.lines().length;
    writeFileSync(join(out, 'result.json'), `${JSON.stringify(redact.value(report), null, 2)}\n`);
  }
  return { report: redact.value(report), out };
}

let endRun = null;

/** Ends what a run that wrote no report still holds. */
async function endUnfinishedRun() {
  if (endRun && !(await endRun())) process.stderr.write(`Windows still holds the browser profile. ${PROFILE_STAYS}\n`);
}

// A dead mock server fails every request that follows, and the first ones say what is wrong.
const SHOWN_HARNESS_ERRORS = 5;

/** What the end of a run prints and the exit code it gives. */
export function outcomeOf(report, { out, strict }) {
  const failed = report.steps.filter((step) => !step.ok && !step.skipped);
  const skipped = report.steps.filter((step) => step.skipped);
  const lost = report.harness_errors;
  const moved = report.shots.filter((shot) => shot.same_moment === false).map((shot) => shot.name);
  const lines = [
    `${report.flow}: ${report.steps.length - failed.length - skipped.length} of ${report.steps.length} steps passed, ${report.requests} requests, ${report.blocked.length} blocked`,
    ...failed.map((step) => `  step ${step.index} ${step.op} failed: ${step.error}`),
    ...(skipped.length ? [`  ${skipped.length} steps were not run`] : []),
    ...(moved.length ? [`  picture and tree are not of one moment: ${moved.join(', ')}`] : []),
    ...(report.error ? [`  error: ${report.error}`] : []),
    ...lost.slice(0, SHOWN_HARNESS_ERRORS).map(({ where, error }) => `  harness error: ${where}: ${error}`),
    ...(lost.length > SHOWN_HARNESS_ERRORS ? [`  ${lost.length - SHOWN_HARNESS_ERRORS} more harness errors are in result.json`] : []),
    ...(report.profile_left ? [`  Windows still holds the browser profile ${report.profile_left}. ${PROFILE_STAYS}`] : []),
    `  outputs in ${out}`,
  ];
  const isBroken = report.error || skipped.length > 0 || lost.length > 0;
  return { text: `${lines.join('\n')}\n`, code: isBroken || (strict && failed.length > 0) ? 1 : 0 };
}

async function main() {
  let options;
  try {
    options = parseArguments(process.argv.slice(2));
  } catch (error) {
    process.stderr.write(`${error.message}\n\n${USAGE}`);
    return 2;
  }
  if (options.help) {
    process.stdout.write(USAGE);
    return 0;
  }
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(signal, async () => {
      await endUnfinishedRun();
      process.exit(130);
    });
  }
  let outcome;
  try {
    outcome = await run(options);
  } catch (error) {
    await endUnfinishedRun();
    process.stderr.write(`${error.message}\n${error instanceof UsageError ? `\n${USAGE}` : ''}`);
    return error instanceof UsageError ? 2 : 1;
  }
  const { report, out } = outcome;
  const { text, code } = outcomeOf(report, { out, strict: options.strict });
  process.stdout.write(text);
  return code;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  process.exitCode = await main();
}
