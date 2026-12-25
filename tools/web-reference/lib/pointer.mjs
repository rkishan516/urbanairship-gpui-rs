// The mouse events behind a `drag` and a `wheel` step.

/**
 * The events of a `drag` step in the shape that `Input.dispatchMouseEvent` takes, each with
 * `at_ms`, the time it is due. The clock starts with the press.
 */
export function dragEvents(step) {
  const { points, hold_ms } = shapeOf(step);
  const [[x, y, wait], ...rest] = points;
  const events = [{ at_ms: 0, type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 }];
  let at_ms = wait;
  for (const [toX, toY, ms] of rest) {
    at_ms += ms;
    events.push({ at_ms, type: 'mouseMoved', x: toX, y: toY, button: 'left', buttons: 1 });
  }
  const end = events.at(-1);
  events.push({ at_ms: at_ms + hold_ms, type: 'mouseReleased', x: end.x, y: end.y, button: 'left', buttons: 0, clickCount: 1 });
  return events;
}

/** The event of a `wheel` step. A positive `deltaY` shows what is further down. */
export function wheelEvent({ at: [x, y], dx = 0, dy = 120 }) {
  return { type: 'mouseWheel', x, y, deltaX: dx, deltaY: dy };
}

/** Both forms of the step as one: the points, each with its time after the one before, and the rest at the end. */
function shapeOf({ from, to, steps = 20, step_ms = 20, points, hold_ms }) {
  if (points) return { points, hold_ms: hold_ms ?? 0 };
  const along = (axis, part) => from[axis] + ((to[axis] - from[axis]) * part) / steps;
  const moves = Array.from({ length: steps }, (_, index) => [along(0, index + 1), along(1, index + 1), step_ms]);
  return { points: [[...from, 0], ...moves], hold_ms: hold_ms ?? 400 };
}
