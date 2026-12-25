import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { allowListFrom, builtPrograms, cargoBuild, chosenFlows, flowsFrom, parseArguments, programsToBuild } from '../lib/plan.mjs';

test('the arguments name the output directory, the flows, the allow list and programs that are built already', () => {
  assert.deepEqual(parseArguments(['--out', 'runs']), { out: 'runs', flows: [] });
  assert.deepEqual(
    parseArguments(['desktop', '--out', 'runs', 'events', '--allow', 'a.json', '--live-check', 'l.exe', '--mock-server', 'm.exe', '--scene-shot', 's.exe']),
    { out: 'runs', flows: ['desktop', 'events'], allow: 'a.json', liveCheck: 'l.exe', mockServer: 'm.exe', sceneShot: 's.exe' },
  );
  assert.deepEqual(parseArguments(['--list']), { list: true, flows: [] });
  assert.deepEqual(parseArguments(['--help']), { help: true, flows: [] });
});

test('wrong arguments are refused with what is wrong', () => {
  for (const [argv, problem] of [
    [[], /--out DIR is missing/],
    [['--out'], /--out needs a value/],
    [['--out', '--allow', 'a.json'], /--out needs a value/],
    [['--out', 'a', '--out', 'b'], /--out is given twice/],
    [['--out', 'a', '--port', '1'], /unknown option "--port"/],
  ]) {
    assert.throws(() => parseArguments(argv), problem, argv.join(' '));
  }
});

const listed = (...flows) => ({ flows: flows.map((flow) => ({ covers: 'something', runs: ['flows/a.json'], ...flow })) });

test('the files of a flow are found next to the list of flows', () => {
  const [flow] = flowsFrom(listed({ name: 'second-start', runs: ['a.json', '../b.json'], scene: 's.json', scene_event: 'app_opened', pause_ms: 5 }), 'base/dir');
  assert.deepEqual(flow, {
    name: 'second-start',
    covers: 'something',
    runs: [resolve('base/dir/a.json'), resolve('base/b.json')],
    scene: resolve('base/dir/s.json'),
    scene_event: 'app_opened',
    pause_ms: 5,
  });
});

test('a list with a faulty flow is refused with the flow and what is wrong', () => {
  for (const [parsed, problem] of [
    [{}, /an object with a list named "flows"/],
    [listed({ name: 'Two Words' }), /flow 1 \(Two Words\): "name" is not in lower case with hyphens/],
    [listed({ name: 'a' }, { name: 'a' }), /flow 2 \(a\): the name is used twice/],
    [listed({ name: 'a', covers: ' ' }), /flow 1 \(a\): "covers" is missing/],
    [listed({ name: 'a', runs: [] }), /flow 1 \(a\): "runs" names no flow file/],
    [listed({ name: 'a', may_fail: 'event' }), /flow 1 \(a\): "may_fail" is not a list of ops/],
    [listed({ name: 'a', window: 'yes', scene: 's.json' }), /flow 1 \(a\): "window" is not true/],
    [listed({ name: 'a', window: true }), /flow 1 \(a\): it has a window and no scene to show in it/],
    [listed({ name: 'a', window: true, scene: 's.json', runs: ['a.json', 'b.json'] }), /flow 1 \(a\): a client with a window keeps nothing for a second run/],
    [listed({ name: 'a', left_out: '' }), /flow 1 \(a\): "left_out" gives no reason/],
    [listed({ name: 'a', skip: true }), /flow 1 \(a\): unknown member "skip"/],
  ]) {
    assert.throws(() => flowsFrom(parsed, '.'), problem, JSON.stringify(parsed));
  }
});

test('a flow that is left out runs only when it is named', () => {
  const flows = flowsFrom(listed({ name: 'first' }, { name: 'slow', left_out: 'takes six minutes' }, { name: 'last' }), '.');
  const names = (wanted) => chosenFlows(flows, wanted).map((flow) => flow.name);
  assert.deepEqual(names([]), ['first', 'last']);
  assert.deepEqual(names(['slow', 'first']), ['slow', 'first']);
  assert.throws(() => names(['frist']), /no flow is called "frist". There are first, slow, last/);
});

test('an accepted difference counts in every flow, or only in the one it stands under', () => {
  const allowFor = allowListFrom(
    { allow: [{ path: 'user-agent', reason: 'everywhere' }], flows: { desktop: [{ endpoint: 'POST /x', reason: 'here' }] } },
    [{ name: 'desktop' }, { name: 'events' }],
  );
  assert.deepEqual(allowFor('events').map((entry) => entry.reason), ['everywhere']);
  assert.deepEqual(allowFor('desktop').map((entry) => entry.reason), ['everywhere', 'here']);
});

test('what is accepted because a client has no window does not count in a flow that has one', () => {
  const allowFor = allowListFrom(
    { allow: [{ path: 'user-agent', reason: 'everywhere' }], without_window: [{ endpoint: 'POST /shown', reason: 'nothing is shown' }] },
    [{ name: 'desktop' }, { name: 'scene-form', window: true }],
  );
  assert.deepEqual(allowFor('desktop').map((entry) => entry.reason), ['everywhere', 'nothing is shown']);
  assert.deepEqual(allowFor('scene-form').map((entry) => entry.reason), ['everywhere']);
});

test('an accepted difference does not count in a flow that its entry excepts', () => {
  const list = (except) => () => allowListFrom({ allow: [{ path: 'a', reason: 'known', except }] }, [{ name: 'desktop' }, { name: 'events' }]);
  const allowFor = list(['events'])();
  assert.deepEqual(allowFor('desktop'), [{ path: 'a', reason: 'known' }]);
  assert.equal(allowFor('desktop')[0], allowFor('desktop')[0], 'the tool tells the entries apart by what they are');
  assert.deepEqual(allowFor('events'), []);
  assert.throws(list(['evnets']), /entry 1 of the allow list excepts the flow "evnets", which does not exist/);
  assert.throws(list('events'), /entry 1 of the allow list: "except" is not a list of flows/);
});

test('an allow list is refused when an entry gives no reason or stands under a flow that does not exist', () => {
  const list = (allow, flows) => () => allowListFrom({ allow, flows }, [{ name: 'desktop' }]);
  assert.throws(list([{ path: 'a' }], {}), /entry 1 of the allow list gives no reason/);
  assert.throws(list([], { desktop: [{ path: 'a', reason: ' ' }] }), /desktop: entry 1 of the allow list gives no reason/);
  assert.throws(list([], { dekstop: [] }), /the allow list names the flow "dekstop", which does not exist/);
});

test('only the programs are built that the flows need and nobody names', () => {
  const [plain, shown] = [{ name: 'desktop' }, { name: 'scene-form', window: true }];
  assert.deepEqual(programsToBuild([plain], {}), ['mockServer', 'liveCheck']);
  assert.deepEqual(programsToBuild([plain, shown], {}), ['mockServer', 'liveCheck', 'sceneShot']);
  assert.deepEqual(programsToBuild([shown], { liveCheck: 'l.exe' }), ['mockServer', 'sceneShot']);
  assert.deepEqual(programsToBuild([plain], { liveCheck: 'l.exe', mockServer: 'm.exe' }), []);
  const built = cargoBuild(['mockServer', 'liveCheck']);
  assert.ok(built.includes('airship-mock-server') && built.includes('live_check'));
  assert.ok(!built.includes('scene_shot') && !built.includes('airship-gpui'));
});

test('the paths of the programs come from what cargo prints, whatever else it prints', () => {
  const artifact = (name, executable) => JSON.stringify({ reason: 'compiler-artifact', target: { name }, executable });
  const printed = [
    artifact('airship', null),
    'not json',
    artifact('airship-mock-server', 'C:/t/debug/airship-mock-server.exe'),
    artifact('live_check', 'C:/t/debug/examples/live_check.exe'),
    artifact('scene_shot', 'C:/t/debug/examples/scene_shot.exe'),
    JSON.stringify({ reason: 'build-finished', success: true }),
  ].join('\n');
  assert.deepEqual(builtPrograms(printed, ['liveCheck']), { liveCheck: 'C:/t/debug/examples/live_check.exe' });
  assert.deepEqual(builtPrograms(printed, ['mockServer', 'liveCheck', 'sceneShot']), {
    mockServer: 'C:/t/debug/airship-mock-server.exe',
    liveCheck: 'C:/t/debug/examples/live_check.exe',
    sceneShot: 'C:/t/debug/examples/scene_shot.exe',
  });
  assert.throws(() => builtPrograms(artifact('live_check', 'x'), ['mockServer', 'liveCheck']), /cargo named no program for airship-mock-server/);
});
