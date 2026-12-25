import assert from 'node:assert/strict';
import { test } from 'node:test';
import { exitCode, flowLine, languageOf, runProblem } from '../lib/outcome.mjs';

test('the language of a client is the one of its registration', () => {
  const registration = (channel) => [
    { method: 'OPTIONS', path: '/api/web-channels', body: null },
    { method: 'POST', path: '/api/web-channels', body: { channel } },
  ];
  assert.equal(languageOf(registration({ locale_language: 'en', locale_country: 'US' })), 'en-US');
  assert.equal(languageOf(registration({ locale_language: 'eo' })), 'eo');
  assert.throws(() => languageOf([{ method: 'GET', path: '/x', body: null }]), /registered no channel/);
});

const step = (index, op, members) => ({ index, op, ok: true, skipped: false, error: null, ...members });

test('a run counts when the client ended by itself and every step worked', () => {
  const result = { steps: [step(0, 'create'), step(1, 'click', { skipped: true })] };
  assert.equal(runProblem({ code: 0, cut: null }, result), null);
});

test('a run that does not count says why', () => {
  const good = { steps: [step(0, 'create')] };
  for (const [ended, result, problem] of [
    [{ code: null, cut: 'did not end in time' }, good, /did not end in time/],
    [{ code: 2, cut: null }, null, /ended with code 2 and left no result/],
    [{ code: 2, cut: null }, good, /ended with code 2/],
    [{ code: 0, cut: null }, { steps: [step(0, 'create'), step(1, 'event', { ok: false, error: 'no name' })] }, /step 1 \(event\) failed: no name/],
    [{ code: 1, cut: null }, { steps: [step(0, 'create')], error: 'the page closed' }, /the page closed/],
  ]) {
    assert.match(runProblem(ended, result), problem);
  }
});

test('a request without a good answer spoils the run, whatever the comparison says of it', () => {
  const steps = [step(0, 'create'), step(1, 'event')];
  const refused = { step: 1, op: 'event', seq: 7, method: 'POST', path: '/warp9/', status: 400, error: 'bad body' };
  const lost = { ...refused, status: null, error: 'connection refused' };
  const of = (result, code = 1, mayFail) => runProblem({ code, cut: null }, { steps, ...result }, mayFail);
  assert.match(of({ problems: [refused] }), /^POST \/warp9\/ in event got 400: bad body$/);
  assert.match(of({ problems: [lost, refused] }), /^POST \/warp9\/ in event got no answer: connection refused, and 1 more$/);
  assert.match(of({ problems: [{ step: null, op: '(end)', error: 'could not close' }] }), /^\(end\): could not close$/);
  assert.match(of({ harness_errors: [{ t_ms: 5, where: 'sending GET /x to the mock', error: 'connect ECONNREFUSED' }] }), /sending GET \/x to the mock: connect ECONNREFUSED/);
  assert.match(of({}), /ended with code 1 and names no reason/);
  assert.equal(of({ problems: [refused] }, 1, ['event']), null, 'the op may fail');
});

test('a refused step is no problem when the flow says that the op may fail', () => {
  const result = { steps: [step(0, 'flag.get', { ok: false, error: 'disabled' }), step(1, 'event', { ok: false, error: 'no name' })] };
  assert.match(runProblem({ code: 1, cut: null }, result, ['flag.get']), /step 1 \(event\) failed/);
  assert.equal(runProblem({ code: 1, cut: null }, result, ['flag.get', 'event']), null);
});

test('the line of a flow says how much is open, or why the flow has no result', () => {
  assert.match(flowLine({ name: 'events', open: 0, covered: 4 }), /^events +ok +0 open, 4 accepted$/);
  assert.match(flowLine({ name: 'events', open: 3, covered: 0 }), /^events +differs +3 open, 0 accepted$/);
  assert.match(flowLine({ name: 'events', problem: 'ours: step 1 (event) failed' }), /^events +failed +ours: step 1 \(event\) failed$/);
});

test('the exit code is 0 without open differences, 1 with some, and 2 when a flow has no result', () => {
  const [ok, differs, failed] = [{ open: 0 }, { open: 2 }, { problem: 'x' }];
  assert.equal(exitCode([ok, ok]), 0);
  assert.equal(exitCode([ok, differs]), 1);
  assert.equal(exitCode([differs, failed, ok]), 2);
});
