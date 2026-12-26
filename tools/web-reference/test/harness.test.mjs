// What the harness decides before a browser runs: where a request may go, what a flow may hold,
// which options the SDK gets and what a recording line looks like.

import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { runInNewContext } from 'node:vm';
import { API_HOSTS, browserArguments, chooseTargets, keepRegionFromPage, outcomeOf, parseArguments, quietFor, routeOf, schemeOf, SCRIPT_HOSTS, USAGE } from '../drive.mjs';
import { loadFlow, resolveFlow, sdkOptions, SHARED_OPS } from '../lib/flow.mjs';
import { harnessPage, readStylesheet, SDK_OPS } from '../lib/page.mjs';
import { readPictures } from '../lib/pictures.mjs';
import { readRecording, Recorder, redactor } from '../lib/recording.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const MOCK = 'http://127.0.0.1:4010';
const MOCK_RUN = {
  mode: 'mock',
  mock: MOCK,
  site: 'eu',
  origin: 'http://localhost:8080',
  scriptHost: SCRIPT_HOSTS.eu,
  allowHosts: ['video.example'],
};
const LIVE_RUN = { ...MOCK_RUN, mode: 'live', mock: null, allowHosts: [] };
const PREFLIGHT = { 'Access-Control-Request-Method': 'POST', Origin: 'http://localhost:8080' };
const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS'];
// The variables that the README's commands set.
const README_ENV = { AIRSHIP_APP_KEY: 'appKey0000000000000000', AIRSHIP_TOKEN: 'made-up-token', AIRSHIP_SITE: 'eu', TEST_USER: 'user-1' };

function withDirectory(use) {
  const directory = mkdtempSync(join(tmpdir(), 'web-reference-'));
  try {
    return use(directory);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

function flowWith(steps, config = {}) {
  return {
    name: 'made up',
    config: { app_key: 'appKey0000000000000000', token: 'made-up-token', site: 'eu', ...config },
    steps,
  };
}

test('a mock run answers every request to one of Airship\'s API hosts itself', () => {
  for (const host of API_HOSTS) {
    for (const method of METHODS) {
      const route = routeOf({ method, url: `https://${host}/api/web-channels`, headers: {} }, MOCK_RUN);
      assert.equal(route, 'api', `${method} ${host}`);
    }
    const preflight = routeOf({ method: 'OPTIONS', url: `https://${host}/warp9/`, headers: PREFLIGHT }, MOCK_RUN);
    assert.equal(preflight, 'preflight', host);
  }
});

test('naming an API host as allowed does not let a mock run reach it', () => {
  const targets = { ...MOCK_RUN, allowHosts: [...API_HOSTS] };
  for (const host of API_HOSTS) {
    const route = routeOf({ method: 'POST', url: `https://${host}/warp9/`, headers: {} }, targets);
    assert.equal(route, 'api', host);
  }
  assert.throws(() => parseArguments(['--flow', 'f', '--out', 'o', '--allow-host', 'aswpapieu.com']), /never reaches/);
});

test('the push worker and the notification permission are left alone unless they are named', () => {
  const needed = ['--flow', 'f', '--out', 'o'];
  const plain = parseArguments(needed);
  assert.equal(plain.pushWorker, undefined);
  assert.equal(plain.notifications, undefined);
  const named = parseArguments([...needed, '--push-worker', 'worker.js', '--notifications', 'denied']);
  assert.equal(named.pushWorker, 'worker.js');
  assert.equal(named.notifications, 'denied');
  assert.throws(() => parseArguments([...needed, '--notifications', 'maybe']), /granted, denied or prompt/);
});

test('a mock run blocks every host it was not told about', () => {
  const urls = [
    'https://example.com/pixel.gif',
    'https://api.example.org/v1/collect',
    'https://sub.aswpapieu.com.example/api/web-channels',
    'http://192.0.2.1/',
    'not a url',
  ];
  for (const url of urls) assert.equal(routeOf({ method: 'GET', url, headers: {} }, MOCK_RUN), 'blocked', url);
});

test('a mock run loads the SDK script and sends nothing to the host it comes from', () => {
  const script = `https://${SCRIPT_HOSTS.eu}/notify/v2/ua-sdk.min.js`;
  assert.equal(routeOf({ method: 'GET', url: script, headers: {} }, MOCK_RUN), 'script');
  assert.equal(routeOf({ method: 'POST', url: script, headers: {} }, MOCK_RUN), 'blocked');
  assert.equal(routeOf({ method: 'GET', url: script.replace('https:', 'http:'), headers: {} }, MOCK_RUN), 'blocked');
  const other = `https://${SCRIPT_HOSTS.us}/notify/v2/ua-sdk.min.js`;
  assert.equal(routeOf({ method: 'GET', url: other, headers: {} }, MOCK_RUN), 'blocked');
});

test('the page, the mock, an allowed host and a data URL each get their own route', () => {
  const route = (method, url, headers = {}) => routeOf({ method, url, headers }, MOCK_RUN);
  assert.equal(route('GET', 'http://localhost:8080/push-worker.js'), 'page');
  assert.equal(route('POST', `${MOCK}/audience-check`), 'mock');
  assert.equal(route('OPTIONS', `${MOCK}/audience-check`, PREFLIGHT), 'preflight');
  assert.equal(route('GET', `${MOCK}/images/harbor.png`), 'mock');
  assert.equal(route('GET', 'https://video.example/embed/abc'), 'allowed');
  assert.equal(route('GET', 'data:text/plain,hello'), 'internal');
  assert.equal(route('GET', 'http://localhost:9999/'), 'blocked');
});

test('only the address that a picture was given for is answered with a picture', () => {
  const url = 'https://pictures.example/a/harbor?size=2';
  const mine = `${MOCK}/images/harbor.png`;
  const targets = { ...MOCK_RUN, pictures: new Map([[url, {}], [mine, {}], ['https://aswpapieu.com/a.png', {}]]) };
  const route = (method, address) => routeOf({ method, url: address, headers: {} }, targets);
  assert.equal(route('GET', url), 'picture');
  assert.equal(route('POST', url), 'blocked');
  for (const other of ['https://pictures.example/a/harbor', 'https://pictures.example/a/harbor?size=3', 'https://pictures.example/', `${url}1`]) {
    assert.equal(route('GET', other), 'blocked', other);
  }
  assert.equal(route('GET', mine), 'mock', 'the mock answers for itself');
  assert.equal(route('GET', 'https://aswpapieu.com/a.png'), 'api');
  assert.equal(routeOf({ method: 'GET', url, headers: {} }, MOCK_RUN), 'blocked', 'no picture was given');
});

test('a picture is given with its address and its file, and what is no picture is refused', () => {
  const pictures = (...given) => parseArguments(['--flow', 'f', '--out', 'o', ...given.flatMap((each) => ['--picture', each])]).pictures;
  assert.deepEqual(pictures(), []);
  assert.deepEqual(pictures('https://Pictures.example/a?b=c#top=d.png', 'http://pictures.example=C:/e f.png'), [
    { url: 'https://pictures.example/a?b=c', file: 'd.png' },
    { url: 'http://pictures.example/', file: 'C:/e f.png' },
  ]);
  for (const wrong of ['a.png', '=a.png', 'https://pictures.example/a', 'https://pictures.example/a=', 'data:image/png=a.png']) {
    assert.throws(() => pictures(wrong), /--picture looks like/, wrong);
  }
  assert.throws(() => pictures('https://pictures.example/a=b.png', 'https://pictures.example/a#x=c.png'), /two pictures/);
  assert.throws(() => parseArguments(['--flow', 'f', '--out', 'o', '--live', '--picture', 'https://pictures.example/a=b.png']), /--picture .*--live/);

  withDirectory((directory) => {
    const file = join(directory, 'a.png');
    writeFileSync(file, 'not found');
    assert.throws(() => readPictures([{ url: 'https://pictures.example/a', file }]), /a\.png is no PNG, JPEG, GIF or WebP/);
    assert.throws(() => readPictures([{ url: 'https://pictures.example/a', file: join(directory, 'none.png') }]), /none\.png/);
    const bytes = Buffer.from('GIF89a and more');
    writeFileSync(file, bytes);
    assert.deepEqual(readPictures([{ url: 'https://pictures.example/a', file }]).get('https://pictures.example/a'), { file, type: 'image/gif', body: bytes });
  });
});

test('a live run lets every request through and tells the API hosts from the rest', () => {
  const route = (method, url) => routeOf({ method, url, headers: {} }, LIVE_RUN);
  assert.equal(route('POST', 'https://aswpapieu.com/api/web-channels'), 'api');
  assert.equal(route('GET', 'https://example.com/picture.png'), 'other');
  assert.equal(route('GET', `https://${SCRIPT_HOSTS.eu}/notify/v2/ua-sdk.min.js`), 'script');
  assert.equal(route('GET', 'http://localhost:8080/'), 'page');
});

test('the defaults are the window of the desktop app', () => {
  const options = parseArguments(['--flow', 'flow.json', '--out', 'out', '--mock', `${MOCK}/`]);
  assert.deepEqual(options.viewport, { width: 480, height: 640 });
  assert.equal(options.origin, 'http://localhost:8080');
  assert.equal(options.page, '/');
  assert.equal(options.background, '#1f2329');
  assert.equal(options.colorScheme, 'light');
  assert.equal(options.mock, MOCK);
  assert.equal(options.live, false);
  assert.equal(options.hideUrls, false);
});

test('the arguments set the viewport, the origin, the colour scheme and the SDK options', () => {
  const options = parseArguments([
    '--flow', 'flow.json', '--out', 'out', '--live',
    '--viewport', '800x600',
    '--origin', 'http://tauri.localhost/some/page',
    '--color-scheme', 'dark',
    '--background', '#ffffff',
    '--allow-host', 'Video.Example',
    '--sdk-options', '{"components":{"inAppAutomation":{"matchBrowserDarkMode":false}}}',
  ]);
  assert.deepEqual(options.viewport, { width: 800, height: 600 });
  assert.equal(options.origin, 'http://tauri.localhost');
  assert.equal(options.page, '/some/page');
  assert.equal(options.colorScheme, 'dark');
  assert.equal(options.background, '#ffffff');
  assert.deepEqual(options.allowHosts, ['video.example']);
  assert.deepEqual(options.sdkOptions, { components: { inAppAutomation: { matchBrowserDarkMode: false } } });
  assert.equal(options.live, true);
});

test('the browser gets the language of the run, and an http origin that it would not trust by itself', () => {
  const argumentsFor = (...argv) => browserArguments(parseArguments(['--flow', 'f', '--out', 'o', ...argv]));
  assert.deepEqual(argumentsFor(), []);
  assert.deepEqual(argumentsFor('--language', 'fr-CA'), ['--lang=fr-CA', '--accept-lang=fr-CA']);
  assert.deepEqual(argumentsFor('--origin', 'http://tauri.localhost'), []);
  assert.deepEqual(argumentsFor('--origin', 'http://app.example'), ['--unsafely-treat-insecure-origin-as-secure=http://app.example']);
  assert.throws(() => argumentsFor('--language', 'fr CA'), /--language looks like en-US/);
});

test('a profile stops telling the page the regional format of the system, and keeps its other preferences', () => {
  const profile = mkdtempSync(join(tmpdir(), 'web-reference-profile-'));
  const file = join(profile, 'Default', 'Preferences');
  const read = () => JSON.parse(readFileSync(file, 'utf8'));
  keepRegionFromPage(profile);
  assert.deepEqual(read(), { edge: { os_region_locale: { share_pref: 2 } } });
  writeFileSync(file, JSON.stringify({ edge: { zoom: 1, os_region_locale: { share_pref: 0 } }, session: 5 }));
  keepRegionFromPage(profile);
  assert.deepEqual(read(), { edge: { zoom: 1, os_region_locale: { share_pref: 2 } }, session: 5 });
  rmSync(profile, { recursive: true, force: true });
});

test('the page is loaded at the path, the query and the fragment that the origin carries', () => {
  const options = parseArguments(['--flow', 'flow.json', '--out', 'out', '--mock', MOCK, '--origin', 'http://localhost:8080/shop/shoes?size=9#top']);
  assert.equal(options.origin, 'http://localhost:8080');
  assert.equal(options.page, '/shop/shoes?size=9#top');
  // The mock is a server, not a page: only its origin counts.
  assert.equal(parseArguments(['--flow', 'f', '--out', 'o', '--mock', `${MOCK}/some/path?x=1`]).mock, MOCK);
});

/** The harness page as text, as a run without options for the page gets it. */
function pageWith(given) {
  const scriptUrl = `https://${SCRIPT_HOSTS.eu}/notify/v2/ua-sdk.min.js`;
  return harnessPage({ scriptUrl, options: {}, background: '#1f2329', hostCss: '', htmlAttributes: {}, ...given });
}

test('the stylesheet of a host app stands after the page\'s own styles and before the script that starts the SDK', () => {
  const { hostCss } = parseArguments(['--flow', 'f', '--out', 'o', '--host-css', 'app.css']);
  assert.equal(hostCss, 'app.css');
  const page = pageWith({ hostCss: 'body { color: #0a4d8c }' });
  const [own, host, start] = ['background: #1f2329', 'body { color: #0a4d8c }', '<script'].map((text) => page.indexOf(text));
  assert.ok(own !== -1 && own < host && host < start, page);
});

test('the page has the font that --font names, and the browser\'s own without it', () => {
  const fontOf = (...given) => parseArguments(['--flow', 'f', '--out', 'o', ...given]).font;
  assert.equal(fontOf(), undefined);
  assert.doesNotMatch(pageWith({}), /font:/);
  // The size is what stands after the last comma, as in the option of scene_shot.
  assert.deepEqual(fontOf('--font', 'Segoe UI,16'), { family: 'Segoe UI', size: 16 });
  assert.deepEqual(fontOf('--font', 'Made, Up,12.5'), { family: 'Made, Up', size: 12.5 });
  const page = pageWith({ font: fontOf('--font', 'Segoe UI,16'), hostCss: 'body { color: #0a4d8c }' });
  const [font, host] = ['body { font: 16px "Segoe UI"; }', 'body { color: #0a4d8c }'].map((text) => page.indexOf(text));
  assert.ok(font !== -1 && font < host, page);
});

test('a font name cannot end the style element or its own quotes', () => {
  const page = pageWith({ font: { family: 'a"</style>\\', size: 16 } });
  assert.ok(page.includes(String.raw`body { font: 16px "a\22 \3c /style>\5c "; }`), page);
});

test('a stylesheet that holds a closing style tag does not end early and keeps its text', () => {
  const page = pageWith({ hostCss: 'a::after { content: "</style>" } b::after { content: "</STYLE>" }' });
  // CSS reads a backslash and a slash as a slash.
  assert.ok(page.includes(String.raw`<style>a::after { content: "<\/style>" } b::after { content: "<\/STYLE>" }</style>`), page);
});

test('a byte order mark does not cost a stylesheet its first rule', () => {
  withDirectory((directory) => {
    const file = join(directory, 'app.css');
    writeFileSync(file, '\ufeffbody { color: #0a4d8c }');
    assert.equal(readStylesheet(file), 'body { color: #0a4d8c }');
  });
});

test('the html element has the attributes that the arguments give it, in place of its own where they share a name', () => {
  const tag = (...attributes) => {
    const { htmlAttributes } = parseArguments(['--flow', 'f', '--out', 'o', ...attributes.flatMap((given) => ['--html-attr', given])]);
    return pageWith({ htmlAttributes }).match(/<html.*>/)[0];
  };
  assert.equal(tag(), '<html lang="en">');
  assert.equal(tag('data-theme=dark', 'class=app wide', 'hidden='), '<html lang="en" data-theme="dark" class="app wide" hidden="">');
  assert.equal(tag('LANG=fr'), '<html lang="fr">');
  assert.equal(tag('style=--mark: "=&"'), '<html lang="en" style="--mark: &quot;=&amp;&quot;">');
});

/**
 * A window in which the script of the harness page ran, and what the page reported. `sdk` is what
 * the SDK does as soon as the page asks for its script.
 */
function windowOfPage(sdk = () => {}) {
  const reported = [];
  const window = Object.assign(new EventTarget(), {
    open: (url) => assert.fail(`the browser would have opened ${url}`),
    __webrefReport: (text) => reported.push(JSON.parse(text)),
  });
  const document = { createElement: () => ({}), head: { appendChild: () => sdk(window) } };
  const [, script] = pageWith({}).match(/<script data-harness>(.*)<\/script>/s);
  runInNewContext(script, { window, document });
  return { window, reported };
}

test('a page with a place for embedded scenes gives it to the SDK before the flow gets the SDK', async () => {
  const { embedded } = parseArguments(['--flow', 'f', '--out', 'o', '--embedded', 'home, "top" </script>,300x120']);
  assert.deepEqual(embedded, { id: 'home, "top" </script>', width: 300, height: 120 });
  const page = pageWith({ embedded });
  assert.ok(page.includes('<div data-harness="place" style="width: 300px; height: 120px"></div>'), page);

  const place = {};
  const calls = [];
  const window = {};
  const document = { createElement: () => ({}), head: { appendChild() {} }, querySelector: (selector) => selector === '[data-harness=place]' && place };
  runInNewContext(page.match(/<script data-harness>(.*?)<\/script>/s)[1], { window: Object.assign(window, { addEventListener() {} }), document });
  const sdk = { components: { embeddedViews: { create: async (...given) => calls.push(given) } } };
  window.UA._async_setup(() => sdk);
  assert.equal(await window.UA, sdk);
  assert.deepEqual(calls, [[place, 'home, "top" </script>']]);
});

test('a place that the SDK does not take is an error of the SDK\'s start', async () => {
  const window = { addEventListener() {} };
  const document = { createElement: () => ({}), head: { appendChild() {} }, querySelector: () => ({}) };
  const page = pageWith({ embedded: { id: 'home', width: 300, height: 120 } });
  runInNewContext(page.match(/<script data-harness>(.*?)<\/script>/s)[1], { window, document });
  window.UA._async_setup(() => ({ components: { embeddedViews: { create: () => { throw new Error('no such place'); } } } }));
  await assert.rejects(() => window.UA, /no such place/);
});

test('a page without a place has none', () => {
  assert.equal(parseArguments(['--flow', 'f', '--out', 'o']).embedded, undefined);
  assert.ok(!pageWith({}).includes('place'), pageWith({}));
});

test('an address that the SDK opens is reported from the time its script is asked for, and nothing opens', () => {
  const { window, reported } = windowOfPage((page) => page.open('https://tidewater.example/deals', '_blank'));
  assert.equal(window.open('mailto:desk@tidewater.example'), null);
  assert.deepEqual(reported, [
    { opened: { url: 'https://tidewater.example/deals', target: '_blank' } },
    { opened: { url: 'mailto:desk@tidewater.example', target: null } },
  ]);
});

/** Sends a click through the elements of `path` to the window and says whether the browser still acts on it. */
function clicked(window, path, handled) {
  const click = new Event('click', { cancelable: true });
  click.composedPath = () => [...path, window];
  if (handled) click.preventDefault();
  return window.dispatchEvent(click);
}

function element(tagName, attributes = {}) {
  return { tagName, hasAttribute: (name) => name in attributes, getAttribute: (name) => attributes[name] ?? null };
}

test('a link that the browser would follow is reported with the address the scene names, and is not followed', () => {
  const { window, reported } = windowOfPage();
  const link = element('A', { href: 'https://tidewater.example', target: '_blank' });
  assert.equal(clicked(window, [element('STRONG'), link, element('DIV')]), false);
  assert.equal(clicked(window, [element('A', { href: 'fares' })]), false);
  assert.deepEqual(reported, [
    { opened: { url: 'https://tidewater.example', target: '_blank' } },
    { opened: { url: 'fares', target: null } },
  ]);
});

test('a click that the scene handled itself or that hit no link is not reported', () => {
  const { window, reported } = windowOfPage();
  clicked(window, [element('A', { href: 'https://tidewater.example' })], 'handled');
  assert.equal(clicked(window, [element('BUTTON'), element('A')]), true);
  assert.deepEqual(reported, []);
});

test('a hidden address leaves its scheme, and nothing when it names none', () => {
  assert.equal(parseArguments(['--flow', 'f', '--out', 'o', '--live', '--hide-urls']).hideUrls, true);
  assert.equal(schemeOf('https://tidewater.example/fares?rider=user-1#top'), 'https');
  assert.equal(schemeOf('mailto:desk@tidewater.example'), 'mailto');
  assert.equal(schemeOf('Tidewater://line/7'), 'tidewater');
  assert.equal(schemeOf('/tickets/user-1'), null);
});

test('a run whose last step ends in silence still waits for what that step makes the SDK send', () => {
  const silent = { open: 0, lastStart: 1000, from: 9000 };
  assert.equal(quietFor(1500, { ...silent, now: 9000 }), false);
  assert.equal(quietFor(1500, { ...silent, now: 10_499 }), false);
  assert.equal(quietFor(1500, { ...silent, now: 10_500 }), true);
  assert.equal(quietFor(1500, { ...silent, lastStart: 9800, now: 10_500 }), false);
  assert.equal(quietFor(1500, { ...silent, open: 1, now: 60_000 }), false);
});

test('arguments that cannot be run are refused with the reason', () => {
  const refused = (argv, reason) => assert.throws(() => parseArguments(argv), reason, argv.join(' '));
  refused(['--out', 'o', '--live'], /--flow is missing/);
  refused(['--flow', 'f', '--live'], /--out is missing/);
  refused(['--flow', 'f', '--out', 'o', '--mock', MOCK, '--live'], /exclude each other/);
  refused(['--flow', 'f', '--out', 'o', '--viewport', '480'], /--viewport/);
  refused(['--flow', 'f', '--out', 'o', '--color-scheme', 'sepia'], /--color-scheme/);
  refused(['--flow', 'f', '--out', 'o', '--site', 'asia'], /--site/);
  refused(['--flow', 'f', '--out', 'o', '--mock', 'ftp://127.0.0.1/'], /--mock is not an http URL/);
  refused(['--flow', 'f', '--out', 'o', '--origin', 'nowhere'], /--origin is not a URL/);
  refused(['--flow', 'f', '--out', 'o', '--sdk-options', '{'], /--sdk-options is not JSON/);
  refused(['--flow', 'f', '--out'], /--out needs a value/);
  refused(['--flow', 'f', '--out', 'o', '--html-attr', 'hidden'], /--html-attr looks like NAME=VALUE/);
  refused(['--flow', 'f', '--out', 'o', '--html-attr', '=dark'], /--html-attr looks like NAME=VALUE/);
  refused(['--flow', 'f', '--out', 'o', '--html-attr', 'a><b=dark'], /--html-attr looks like NAME=VALUE/);
  for (const place of ['home', '300x120', ',300x120', 'home,300', 'home,0x120', 'home,300x120px']) {
    refused(['--flow', 'f', '--out', 'o', '--embedded', place], /--embedded looks like ID,480x200/);
  }
  for (const font of ['Arial', 'Arial,', ',16', 'Arial,0', 'Arial,-1', 'Arial,large', 'Arial,16px']) {
    refused(['--flow', 'f', '--out', 'o', '--font', font], /--font looks like Segoe UI,16/);
  }
  refused(['--flow', 'f', '--out', 'o', '--fast'], /unknown argument --fast/);
});

test('the usage names every argument the tool reads', () => {
  const flags = [
    '--flow', '--out', '--mock', '--live', '--site', '--origin', '--background', '--viewport', '--color-scheme',
    '--font', '--host-css', '--html-attr', '--embedded', '--allow-host', '--picture', '--sdk-options', '--step-timeout', '--pending-after', '--profile', '--hide-urls',
    '--strict',
  ];
  for (const flag of flags) assert.ok(USAGE.includes(flag), flag);
  assert.equal(parseArguments(['--help']).help, true);
});

test('a flow that names a real site runs only when told against what', () => {
  const real = { site: 'eu' };
  assert.throws(() => chooseTargets({ live: false }, real), /--mock URL .* or --live/);
  assert.deepEqual(chooseTargets({ live: false, mock: MOCK }, real), { mode: 'mock', mock: MOCK, site: 'eu' });
  assert.deepEqual(chooseTargets({ live: true }, { site: 'us' }), { mode: 'live', mock: null, site: 'us' });
});

test('a flow whose site is a mock URL runs against that mock and never live', () => {
  const mocked = { site: `${MOCK}/` };
  assert.deepEqual(chooseTargets({ live: false }, mocked), { mode: 'mock', mock: MOCK, site: 'eu' });
  assert.deepEqual(chooseTargets({ live: false, site: 'us' }, mocked), { mode: 'mock', mock: MOCK, site: 'us' });
  assert.throws(() => chooseTargets({ live: true }, mocked), /--live needs a flow whose site is eu or us/);
});

test('names in ${} are filled in from the environment, wherever they stand', () => {
  const flow = resolveFlow(
    flowWith([{ op: 'contact.identify', id: '${TEST_USER}' }, { op: 'event', name: 'app_opened', properties: { who: ['${TEST_USER}'] } }], {
      app_key: '${APP_KEY}',
    }),
    { TEST_USER: 'user-1', APP_KEY: 'appKey0000000000000000' },
  );
  assert.equal(flow.config.app_key, 'appKey0000000000000000');
  assert.equal(flow.steps[0].id, 'user-1');
  assert.deepEqual(flow.steps[1].properties, { who: ['user-1'] });
});

test('a flow does not start while a name it needs is not set, and says which', () => {
  const flow = flowWith([{ op: 'contact.identify', id: '${TEST_USER}' }], { app_key: '${APP_KEY}', token: '${TOKEN}' });
  assert.throws(() => resolveFlow(flow, { TOKEN: '' }), (error) => {
    for (const name of ['APP_KEY', 'TOKEN', 'TEST_USER']) assert.ok(error.message.includes(name), name);
    return true;
  });
});

test('an unknown op stops the flow before it starts and is named', () => {
  const flow = flowWith([{ op: 'create' }, { op: 'channel.rename', to: 'x' }]);
  assert.throws(() => resolveFlow(flow, {}), /step 1: unknown op "channel.rename"/);
});

test('a step that lacks a member, a wait for something unknown and an unknown key are named', () => {
  const flow = flowWith([
    { op: 'locale.set', language: 'en' },
    { op: 'wait_for', what: 'banner' },
    { op: 'key', key: 'F5' },
    { op: 'type', label: 'Email' },
  ]);
  assert.throws(() => resolveFlow(flow, {}), (error) => {
    assert.match(error.message, /step 0 \(locale\.set\): "country" is missing/);
    assert.match(error.message, /step 1 \(wait_for\): "what" is "banner"/);
    assert.match(error.message, /step 2 \(key\): "F5" is not one of/);
    assert.match(error.message, /step 3 \(type\): "text" is missing/);
    return true;
  });
});

test('a click needs the text of a control or the point it clicks, and not both', () => {
  resolveFlow(flowWith([{ op: 'click', text: 'Continue' }, { op: 'click', at: [248, 499] }]), {});
  const flow = flowWith([{ op: 'click' }, { op: 'click', text: 'Continue', at: [248, 499] }, { op: 'click', at: [248] }]);
  assert.throws(() => resolveFlow(flow, {}), (error) => {
    assert.match(error.message, /step 0 \(click\): needs either "text", or "at"/);
    assert.match(error.message, /step 1 \(click\): needs either "text", or "at"/);
    assert.match(error.message, /step 2 \(click\): "at" is not \[x, y\]/);
    return true;
  });
});

test('a drag needs its two ends or its list of points, in the shape a point has', () => {
  resolveFlow(flowWith([
    { op: 'drag', from: [400, 300], to: [100, 300] },
    { op: 'drag', points: [[400, 300, 0], [100, 300, 16]] },
  ]), {});
  const flow = flowWith([
    { op: 'drag', from: [400, 300] },
    { op: 'drag', from: [400, 300], to: [100, 300], points: [[400, 300, 0], [100, 300, 16]] },
    { op: 'drag', from: { x: 400, y: 300 }, to: [100, 300] },
    { op: 'drag', points: [[400, 300, 0]] },
    { op: 'drag', points: [[400, 300], [100, 300]] },
    { op: 'drag', from: [400, 300], to: [100, 300], steps: 0, step_ms: '20', hold_ms: -1 },
  ]);
  assert.throws(() => resolveFlow(flow, {}), (error) => {
    assert.match(error.message, /step 0 \(drag\): needs either "from" and "to", or "points"/);
    assert.match(error.message, /step 1 \(drag\): needs either "from" and "to", or "points"/);
    assert.match(error.message, /step 2 \(drag\): "from" is not \[x, y\]/);
    assert.match(error.message, /step 3 \(drag\): "points" is not a list of two or more \[x, y, ms\]/);
    assert.match(error.message, /step 4 \(drag\): "points" is not a list of two or more \[x, y, ms\]/);
    assert.match(error.message, /step 5 \(drag\): "steps" is not a whole number from 1/);
    assert.match(error.message, /step 5 \(drag\): "step_ms" is not a number from 0/);
    assert.match(error.message, /step 5 \(drag\): "hold_ms" is not a number from 0/);
    return true;
  });
});

test('a wheel step needs the point it turns over, and its amounts are numbers', () => {
  resolveFlow(flowWith([{ op: 'wheel', at: [240, 300] }, { op: 'wheel', at: [240, 300], dx: 120, dy: -40 }]), {});
  const flow = flowWith([{ op: 'wheel', dy: 120 }, { op: 'wheel', at: 240 }, { op: 'wheel', at: [240, 300], dx: '1', dy: null }]);
  assert.throws(() => resolveFlow(flow, {}), (error) => {
    assert.match(error.message, /step 0 \(wheel\): "at" is missing/);
    assert.match(error.message, /step 1 \(wheel\): "at" is not \[x, y\]/);
    assert.match(error.message, /step 2 \(wheel\): "dx" is not a number/);
    assert.match(error.message, /step 2 \(wheel\): "dy" is not a number/);
    return true;
  });
});

/** Every call that an op makes, in words. An object of the SDK answers each call with itself. */
async function callsOf(op, step) {
  const calls = [];
  const recorder = (path) =>
    new Proxy(function () {}, {
      get: (_, name) => (name === 'then' ? undefined : recorder(path ? `${path}.${name}` : name)),
      set: (_, name, value) => {
        calls.push(`${path}.${name} = ${JSON.stringify(value)}`);
        return true;
      },
      apply: (_, __, args) => {
        calls.push(`${path}(${args.map((arg) => (typeof arg === 'function' ? 'the answer' : JSON.stringify(arg))).join(', ')})`);
        return recorder(path);
      },
      construct: (_, args) => {
        calls.push(`new ${path}(${args.map((arg) => JSON.stringify(arg)).join(', ')})`);
        return recorder('event');
      },
    });
  await SDK_OPS[op](recorder(''), { op, ...step });
  return calls;
}

test('an edit of tags names one group, or several groups in one edit', async () => {
  assert.deepEqual(await callsOf('channel.tags', { group: 'device', set: ['b', 'a'] }), [
    'channel.editTags()',
    'channel.editTags.set("device", ["b","a"])',
    'channel.editTags.apply()',
  ]);
  assert.deepEqual(
    await callsOf('contact.tags', { groups: { loyalty: { add: ['gold'], remove: ['silver'] }, device: { set: [] } } }),
    [
      'contact.editTags()',
      'contact.editTags.add("loyalty", ["gold"])',
      'contact.editTags.remove("loyalty", ["silver"])',
      'contact.editTags.set("device", [])',
      'contact.editTags.apply()',
    ],
  );
  assert.throws(() => resolveFlow(flowWith([{ op: 'contact.tags', set: ['a'] }]), {}), /needs either "group", or "groups"/);
});

test('attributes and subscription lists are edited on the channel and on the contact', async () => {
  assert.deepEqual(await callsOf('channel.attributes', { set: { city: 'Lisbon' }, remove: ['seat'] }), [
    'channel.editAttributes()',
    'channel.editAttributes.set("city", "Lisbon")',
    'channel.editAttributes.remove("seat")',
    'channel.editAttributes.apply()',
  ]);
  assert.deepEqual(await callsOf('channel.subscriptions', { subscribe: ['news'], unsubscribe: ['offers'] }), [
    'channel.subscriptions.edit()',
    'channel.subscriptions.edit.subscribe("news")',
    'channel.subscriptions.edit.unsubscribe("offers")',
    'channel.subscriptions.edit.apply()',
  ]);
  assert.deepEqual(await callsOf('contact.subscriptions', { scope: 'app', subscribe: ['news'], unsubscribe: ['offers'] }), [
    'contact.subscriptions.edit()',
    'contact.subscriptions.edit.subscribe("news", "app")',
    'contact.subscriptions.edit.unsubscribe("offers", "app")',
    'contact.subscriptions.edit.apply()',
  ]);
});

test('an event carries the fields that the step has, and identifiers are an edit of their own', async () => {
  assert.deepEqual(await callsOf('event', { name: 'app_opened', value: null }), ['new CustomEvent("app_opened", , )', 'event.track()']);
  assert.deepEqual(
    await callsOf('event', { name: 'fare_bought', value: 9.5, properties: { seat: '4A' }, transaction_id: 't-1', interaction_type: 'cart', interaction_id: 'c-1' }),
    [
      'new CustomEvent("fare_bought", 9.5, {"seat":"4A"})',
      'event.transactionId = "t-1"',
      'event.interactionType = "cart"',
      'event.interactionId = "c-1"',
      'event.track()',
    ],
  );
  assert.deepEqual(await callsOf('identifiers', { add: { crm: '42' }, remove: ['old'] }), [
    'analytics.associatedIdentifiers.edit()',
    'analytics.associatedIdentifiers.edit.add("crm", "42")',
    'analytics.associatedIdentifiers.edit.remove("old")',
    'analytics.associatedIdentifiers.edit.apply()',
  ]);
});

test('feature flags and preference centers are asked for by name', async () => {
  assert.deepEqual(await callsOf('flag.get', { name: 'quick_rebook' }), ['components.featureFlags.get("quick_rebook")']);
  assert.deepEqual(await callsOf('flag.interaction', { name: 'quick_rebook' }), [
    'components.featureFlags.get("quick_rebook")',
    'components.featureFlags.trackInteraction(the answer)',
  ]);
  assert.deepEqual(await callsOf('preference_center.list', {}), ['components.preferenceCenters.list()']);
  assert.deepEqual(await callsOf('preference_center.get', { id: 'tidewater' }), ['components.preferenceCenters.get("tidewater")']);
});

test('a site that is neither eu, us nor a URL is refused', () => {
  assert.throws(() => resolveFlow(flowWith([], { site: 'asia' }), {}), /config\.site is "asia"/);
  assert.equal(resolveFlow(flowWith([], { site: 'us' }), {}).config.site, 'us');
  assert.equal(resolveFlow(flowWith([], { site: `${MOCK}/` }), {}).config.site, `${MOCK}/`);
});

test('the flows of this directory load and use only ops that the other tools have too', () => {
  for (const name of ['desktop-flow.json', 'pointer-flow.json', 'scene.json']) {
    const flow = loadFlow(join(HERE, '..', 'flows', name), README_ENV);
    for (const { op } of flow.steps) assert.ok(op in SHARED_OPS, `${name}: ${op}`);
  }
});

test('a flow that shows one scene stops when the scene does not come', () => {
  for (const file of [join(HERE, '..', 'flows', 'scene.json'), join(HERE, '..', '..', 'scene-parity', 'scene-flow.json')]) {
    const wait = loadFlow(file, README_ENV).steps.find((step) => step.op === 'wait_for' && step.what === 'scene');
    assert.equal(wait.required, true, file);
  }
});

const finished = (members) => ({ flow: 'made up', steps: [{ index: 0, op: 'create', ok: true, skipped: false }], requests: 3, blocked: [], harness_errors: [], shots: [], error: null, profile_left: null, ...members });

test('a run in which the harness lost a request does not end with 0 and says what was lost', () => {
  const lost = { t_ms: 10, where: 'sending POST /warp9/ to the mock', error: 'connect ECONNREFUSED 127.0.0.1:4010' };
  const { code, text } = outcomeOf(finished({ harness_errors: [lost] }), { out: 'out', strict: false });
  assert.equal(code, 1);
  assert.match(text, /harness error: sending POST \/warp9\/ to the mock: connect ECONNREFUSED/);
});

test('the errors of the harness are printed up to a number and the rest is counted', () => {
  const lost = Array.from({ length: 40 }, (_, at) => ({ t_ms: at, where: `request ${at}`, error: 'refused' }));
  const { text } = outcomeOf(finished({ harness_errors: lost }), { out: 'out', strict: false });
  assert.equal(text.match(/harness error:/g).length, 5);
  assert.match(text, /35 more harness errors/);
});

test('a picture and a tree that are not of one moment are named', () => {
  const shots = [{ name: 'rests', same_moment: true }, { name: 'turns', same_moment: false }, { name: 'slides', same_moment: false }];
  const { text } = outcomeOf(finished({ shots }), { out: 'out', strict: true });
  assert.match(text, /not of one moment: turns, slides\n/);
  assert.doesNotMatch(outcomeOf(finished({ shots: shots.slice(0, 1) }), { out: 'out', strict: true }).text, /moment/);
});

test('a failed step ends the run with 1 only when it was required or the run is strict', () => {
  const failed = { index: 1, op: 'click', ok: false, skipped: false, error: 'no control' };
  const skipped = { index: 2, op: 'shot', ok: false, skipped: true };
  const code = (steps, strict) => outcomeOf(finished({ steps }), { out: 'out', strict }).code;
  assert.deepEqual([code([], true), code([failed], false), code([failed], true), code([failed, skipped], false)], [0, 0, 1, 1]);
});

test('the desktop flow makes the options the desktop app passes', () => {
  const flow = loadFlow(join(HERE, '..', 'flows', 'desktop-flow.json'), README_ENV);
  assert.equal(flow.steps.length, 24);
  assert.equal(flow.steps.find((step) => step.op === 'contact.identify').id, 'user-1');
  assert.deepEqual(sdkOptions(flow.config), {
    appKey: 'appKey0000000000000000',
    token: 'made-up-token',
    appVersion: flow.config.app_version,
    enabledFeatures: ['contacts', 'tags_and_attributes'],
    components: { inAppAutomation: { enabled: true, startInPausedState: true } },
    debug: false,
  });
  assert.throws(() => loadFlow(join(HERE, '..', 'flows', 'desktop-flow.json'), {}), /AIRSHIP_APP_KEY/);
});

test('a flow file that is not JSON is an error that names the file', () => {
  withDirectory((directory) => {
    const file = join(directory, 'broken.json');
    writeFileSync(file, '{ "name": ');
    assert.throws(() => loadFlow(file, {}), (error) => error.message.includes('broken.json'));
  });
});

test('SDK options leave out what the flow does not set and merge extra ones into a component', () => {
  const plain = sdkOptions({ app_key: 'k', token: 't', app_version: '1.0.0' });
  assert.deepEqual(plain, { appKey: 'k', token: 't', appVersion: '1.0.0', debug: false });
  const merged = sdkOptions(
    { app_key: 'k', token: 't', in_app_automation: { enabled: true, start_paused: false } },
    { components: { inAppAutomation: { displayIntervalMs: 4000 } }, dataCollectionOptInEnabled: true },
  );
  assert.deepEqual(merged.components, {
    inAppAutomation: { enabled: true, startInPausedState: false, displayIntervalMs: 4000 },
  });
  assert.equal(merged.dataCollectionOptInEnabled, true);
});

test('a recording line holds the request and its answer in the shared format', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const recorder = new Recorder({ file, recorder: 'web', token: 'made-up-token', startedAt: Date.now() });
    const seq = recorder.begin({
      method: 'POST',
      url: 'https://aswpapieu.com/api/web-channels?tag=a&tag=b&name=caf%C3%A9',
      headers: [{ name: 'Content-Type', value: 'application/json' }, { name: 'X-UA-Appkey', value: 'appKey0000000000000000' }],
      body: Buffer.from('{"channel":{"device_type":"web"}}'),
    });
    recorder.finish(seq, { status: 201, headers: { 'Content-Type': 'application/json' }, body: Buffer.from('{"ok":true}') });
    recorder.close();
    const [line] = readRecording(file);
    assert.deepEqual(Object.keys(line), [
      'seq', 't_ms', 'recorder', 'method', 'url', 'path', 'query', 'headers', 'body', 'status', 'response_headers', 'response_body',
    ]);
    assert.equal(line.seq, 1);
    assert.equal(line.recorder, 'web');
    assert.equal(line.path, '/api/web-channels');
    assert.deepEqual(line.query, { tag: 'b', name: 'café' });
    assert.deepEqual(line.headers, { 'content-type': 'application/json', 'x-ua-appkey': 'appKey0000000000000000' });
    assert.deepEqual(line.body, { channel: { device_type: 'web' } });
    assert.equal(line.status, 201);
    assert.deepEqual(line.response_headers, { 'content-type': 'application/json' });
    assert.deepEqual(line.response_body, { ok: true });
    assert.equal(typeof line.t_ms, 'number');
  });
});

test('a body that is not JSON is recorded as text or base64, and an empty one as null', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const recorder = new Recorder({ file, recorder: 'web', token: '', startedAt: Date.now() });
    const bodies = [Buffer.from('plain words'), Buffer.from([0xff, 0xfe, 0x00, 0x01]), Buffer.alloc(0), undefined];
    for (const body of bodies) recorder.finish(recorder.begin({ method: 'POST', url: 'http://127.0.0.1:1/x', headers: {}, body }), { status: 200 });
    recorder.close();
    const recorded = readRecording(file).map((line) => line.body);
    assert.deepEqual(recorded, [{ text: 'plain words' }, { base64: '//4AAQ==' }, null, null]);
  });
});

test('lines stand in the order the requests started, and a request without an answer has status null', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const recorder = new Recorder({ file, recorder: 'web', token: '', startedAt: Date.now() });
    const first = recorder.begin({ method: 'GET', url: 'http://127.0.0.1:1/first', headers: {} });
    const second = recorder.begin({ method: 'GET', url: 'http://127.0.0.1:1/second', headers: {} });
    const third = recorder.begin({ method: 'GET', url: 'http://127.0.0.1:1/third', headers: {} });
    recorder.finish(second, { status: 200 });
    assert.equal(readFileSync(file, 'utf8'), '', 'the second line waits for the first');
    recorder.finish(first, { status: 404 });
    assert.deepEqual(readRecording(file).map((line) => line.path), ['/first', '/second']);
    recorder.close();
    const lines = readRecording(file);
    assert.deepEqual(lines.map((line) => [line.seq, line.path, line.status]), [[1, '/first', 404], [2, '/second', 200], [3, '/third', null]]);
    assert.equal(third, 3);
  });
});

test('the SDK token and the value of an authorization header never reach a recording', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const token = 'made up/token+1';
    const recorder = new Recorder({ file, recorder: 'web', token, startedAt: Date.now() });
    const seq = recorder.begin({
      method: 'POST',
      url: `https://aswpapieu.com/api/web-channels?token=${encodeURIComponent(token)}`,
      headers: { Authorization: `Bearer ${token}`, 'X-Other': `seen ${token}` },
      body: Buffer.from(JSON.stringify({ note: `the token is ${token}`, basic: Buffer.from(token).toString('base64') })),
    });
    recorder.finish(seq, { status: 401, headers: { Authorization: 'Bearer another-secret' }, body: Buffer.from(`no ${token} here`) });
    recorder.close();
    const text = readFileSync(file, 'utf8');
    for (const spelling of [token, encodeURIComponent(token), Buffer.from(token).toString('base64'), 'another-secret']) {
      assert.ok(!text.includes(spelling), spelling);
    }
    const [line] = readRecording(file);
    assert.equal(line.headers.authorization, '<redacted>');
    assert.equal(line.response_headers.authorization, '<redacted>');
    assert.equal(line.headers['x-other'], 'seen <token>');
    assert.equal(line.query.token, '<token>');
    assert.equal(line.body.note, 'the token is <token>');
    assert.deepEqual(line.response_body, { text: 'no <token> here' });
  });
});

test('a token that the server issues is not written either, where it is issued or where it is used', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const issued = 'contact-token-0123456789abcdef';
    const recorder = new Recorder({ file, recorder: 'web', token: 'made-up-token', startedAt: Date.now() });
    const identify = recorder.begin({ method: 'POST', url: 'https://aswpapieu.com/api/contacts/identify/v2_web', headers: {} });
    recorder.finish(identify, {
      status: 200,
      body: Buffer.from(JSON.stringify({ ok: true, contact: { contact_id: 'c-1' }, token: issued, token_expires_in: 3600000 })),
    });
    const later = recorder.begin({
      method: 'GET',
      url: `https://aswpapieu.com/api/remote-data-contact/web/c-1?seen=${issued}`,
      headers: { 'X-Echo': issued },
    });
    recorder.finish(later, { status: 200 });
    recorder.close();
    assert.ok(!readFileSync(file, 'utf8').includes(issued));
    const lines = readRecording(file);
    assert.equal(lines[0].response_body.token, '<issued token>');
    assert.equal(lines[0].response_body.token_expires_in, 3600000);
    assert.equal(lines[1].headers['x-echo'], '<issued token>');
    assert.equal(lines[1].query.seen, '<issued token>');
    assert.ok(!JSON.stringify(recorder.lines()).includes(issued));
  });
});

test('no output tells the id of a contact, wherever the id was first seen', () => {
  withDirectory((directory) => {
    const file = join(directory, 'requests.jsonl');
    const redact = redactor('made-up-token');
    const recorder = new Recorder({ file, recorder: 'web', redact, startedAt: Date.now() });
    const send = (path, { headers = {}, body = null, answer = null } = {}) => {
      const bytes = (value) => (value ? Buffer.from(JSON.stringify(value)) : null);
      const seq = recorder.begin({ method: 'POST', url: `https://api.test${path}`, headers, body: bytes(body) });
      recorder.finish(seq, { status: 200, body: bytes(answer) });
    };
    send('/api/contacts/identify/v2_web', { answer: { contact: { contact_id: 'id-in-the-answer-1' } } });
    send('/api/contacts/id-in-the-path-0001');
    send('/api/remote-data-contact/web/id-in-the-path-0002');
    send('/warp9/', { headers: { 'X-UA-Contact-ID': 'id-in-the-header-1' } });
    send('/audience-check', { body: { by: [{ contact_id: 'id-in-the-body-001' }], again: 'id-in-the-answer-1' } });
    recorder.close();

    const lines = readRecording(file);
    assert.equal(lines[0].response_body.contact.contact_id, '<contact-1>');
    assert.equal(lines[0].path, '/api/contacts/identify/v2_web');
    assert.equal(lines[1].path, '/api/contacts/<contact-2>');
    assert.equal(lines[2].path, '/api/remote-data-contact/web/<contact-3>');
    assert.equal(lines[3].headers['x-ua-contact-id'], '<contact-4>');
    assert.deepEqual(lines[4].body, { by: [{ contact_id: '<contact-5>' }], again: '<contact-1>' });
    assert.ok(!readFileSync(file, 'utf8').includes('id-in-the'));
    assert.equal(redact.text('POST /api/contacts/id-in-the-path-0001'), 'POST /api/contacts/<contact-2>');
  });
});

test('a redactor that the harness shares with its recorder hides an issued token in the other outputs too', () => {
  withDirectory((directory) => {
    const redact = redactor('made-up-token');
    const recorder = new Recorder({ file: join(directory, 'requests.jsonl'), recorder: 'web', redact, startedAt: Date.now() });
    const seq = recorder.begin({ method: 'POST', url: 'https://aswpapieu.com/api/contacts/identify/v2_web', headers: {} });
    recorder.finish(seq, { status: 200, body: Buffer.from('{"token":"contact-token-0123456789abcdef"}') });
    recorder.close();
    assert.equal(redact.text('log: contact-token-0123456789abcdef and made-up-token'), 'log: <issued token> and <token>');
    assert.deepEqual(redact.value({ note: ['contact-token-0123456789abcdef'] }), { note: ['<issued token>'] });
  });
});
