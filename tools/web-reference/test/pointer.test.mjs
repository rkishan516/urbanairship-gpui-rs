// Which mouse events a step sends to the page, and when, from the numbers in the step.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { dragEvents, wheelEvent } from '../lib/pointer.mjs';

const moments = (step) => dragEvents(step).map(({ at_ms, type, x, y }) => [at_ms, type, x, y]);

test('a drag between two points moves in equal parts, rests, and releases where it ended', () => {
  assert.deepEqual(moments({ from: [400, 300], to: [100, 330], steps: 3, step_ms: 50, hold_ms: 200 }), [
    [0, 'mousePressed', 400, 300],
    [50, 'mouseMoved', 300, 310],
    [100, 'mouseMoved', 200, 320],
    [150, 'mouseMoved', 100, 330],
    [350, 'mouseReleased', 100, 330],
  ]);
});

test('a drag that names only its ends makes 20 moves, one every 20 ms, and rests 400 ms', () => {
  const events = moments({ from: [400, 300], to: [100, 300] });
  const moves = events.slice(1, -1);
  assert.deepEqual(moves.map(([at]) => at), Array.from({ length: 20 }, (_, index) => (index + 1) * 20));
  assert.deepEqual(moves[0], [20, 'mouseMoved', 385, 300]);
  assert.deepEqual(events.at(-1), [800, 'mouseReleased', 100, 300]);
});

test('a drag with a shape reaches each point at its own time and does not rest unless told to', () => {
  const points = [[400, 300, 100], [300, 300, 50], [250, 310, 16]];
  assert.deepEqual(moments({ points }), [
    [0, 'mousePressed', 400, 300],
    [150, 'mouseMoved', 300, 300],
    [166, 'mouseMoved', 250, 310],
    [166, 'mouseReleased', 250, 310],
  ]);
  assert.deepEqual(moments({ points, hold_ms: 30 }).at(-1), [196, 'mouseReleased', 250, 310]);
});

test('the left button is down from the press until the release', () => {
  const buttons = dragEvents({ from: [400, 300], to: [100, 300], steps: 2 }).map((event) => [event.type, event.buttons]);
  assert.deepEqual(buttons, [
    ['mousePressed', 1],
    ['mouseMoved', 1],
    ['mouseMoved', 1],
    ['mouseReleased', 0],
  ]);
});

test('a wheel step turns 120 pixels down unless it names its own amounts', () => {
  assert.deepEqual(wheelEvent({ at: [240, 300] }), { type: 'mouseWheel', x: 240, y: 300, deltaX: 0, deltaY: 120 });
  assert.deepEqual(wheelEvent({ at: [30, 40], dx: 50, dy: -60 }), { type: 'mouseWheel', x: 30, y: 40, deltaX: 50, deltaY: -60 });
});
