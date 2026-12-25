// What still says something about an id or a time after its value is known to differ from run to
// run: which ids of the two runs stand for each other, and how far a time is from its request.

// Two runs of one client differed by 0.6 seconds in how far a time is from its request, by 0.25
// seconds in the distance of two events beyond what their requests show, and by 0.1 in a span.
/** Seconds that a time may be nearer to its request in one run. The server tells whole seconds. */
export const TIME_PLAY = 1.5;
/** Seconds that a span, or the distance of two events, may be longer in one run. */
export const SPAN_PLAY = 0.5;
/** Seconds from which two events count as one after the other, and a span as measured. */
export const APART = 0.1;

const pairKey = (left, right) => JSON.stringify([left, right]);

/**
 * Finds the id of the right run that stands for each id of the left run. `slots` are the places
 * where both runs have an id, in the order of the left run. Each slot votes for its pair, and an
 * id gets one partner at most. `kinds` holds per side what the server called an id in its answers:
 * a channel never stands for a contact, however often one is in the place of the other.
 */
export function matchIds(slots, kinds) {
  const votes = new Map();
  for (const { left, right } of slots) {
    const key = pairKey(left, right);
    if (!votes.has(key)) votes.set(key, { left, right, count: 0 });
    votes.get(key).count += 1;
  }
  const sameKind = ({ left, right }) => {
    const [ofLeft, ofRight] = [kinds.left.get(left), kinds.right.get(right)];
    return !ofLeft || !ofRight || [...ofLeft].some((kind) => ofRight.has(kind));
  };
  const partner = { left: new Map(), right: new Map() };
  for (const pair of [...votes.values()].filter(sameKind).sort((a, b) => b.count - a.count)) {
    if (partner.left.has(pair.left) || partner.right.has(pair.right)) continue;
    partner.left.set(pair.left, pair.right);
    partner.right.set(pair.right, pair.left);
  }

  const numbers = new Map();
  for (const { left } of slots) if (!numbers.has(left)) numbers.set(left, numbers.size + 1);
  const unmatched = new Map();
  for (const { right } of slots) {
    if (!partner.right.has(right) && !unmatched.has(right)) unmatched.set(right, numbers.size + unmatched.size + 1);
  }
  return {
    same: (left, right) => partner.left.get(left) === right,
    left: (id) => `<uuid ${numbers.get(id)}>`,
    right: (id) => `<uuid ${unmatched.get(id) ?? numbers.get(partner.right.get(id))}>`,
  };
}

/** A time of a recording in seconds since 1970, or null. One without a zone is read as UTC. */
export function secondsOf(value) {
  const number = typeof value === 'number' ? value : /^\d+(\.\d+)?$/.test(value) ? Number(value) : null;
  if (number !== null) return number >= 1e11 ? number / 1000 : number;
  if (typeof value !== 'string') return null;
  const parsed = Date.parse(/^\d{4}-\d{2}-\d{2}T[\d:.]+$/.test(value) ? `${value}Z` : value);
  return Number.isNaN(parsed) ? null : parsed / 1000;
}

const median = (numbers) => [...numbers].sort((a, b) => a - b)[Math.floor(numbers.length / 2)];

/**
 * When a recording began, in seconds since 1970. The clock of the server says it, in whole
 * seconds that have begun, so each answer leaves a second in which it can have been. `lines` are
 * requests to one server. A recording whose answers have no date is measured by `sent`, the times
 * at which the client says it sent a request, of which most have to be right.
 */
export function startOf(lines, sent) {
  const start = (line, seconds) => seconds - (line.t_ms ?? 0) / 1000;
  const starts = (slots) => slots.map(({ line, value }) => start(line, secondsOf(value))).filter(Number.isFinite);
  const dated = starts(lines.filter((line) => line.response_headers?.date).map((line) => ({ line, value: line.response_headers.date })));
  if (dated.length > 0) {
    const [earliest, latest] = [Math.max(...dated), Math.min(...dated) + 1];
    return earliest <= latest ? (earliest + latest) / 2 : median(dated) + 0.5;
  }
  const told = starts(sent);
  return told.length > 0 ? median(told) : 0;
}

function lengthOf(seconds) {
  const [size, unit] = [[86400, 'days'], [3600, 'hours'], [60, 'minutes']].find(([least]) => seconds >= 2 * least) ?? [1, 'seconds'];
  return `${size === 1 ? seconds.toFixed(1) : Math.round(seconds / size)} ${unit}`;
}

/** How far a time is from its request, in words. */
export function fromRequest(seconds) {
  if (Math.abs(seconds) <= TIME_PLAY) return 'at its request';
  return `${lengthOf(Math.abs(seconds))} ${seconds < 0 ? 'before' : 'after'} its request`;
}

/** How far an event is from the one before it, in words. */
export function fromEvent(seconds) {
  if (Math.abs(seconds) < 0.05) return 'with the event before';
  return `${lengthOf(Math.abs(seconds))} ${seconds < 0 ? 'before' : 'after'} the event before`;
}

/**
 * Whether a time is nearer to its request in one of two runs, which took `lengths` seconds from
 * their first request to their last. A time from long before its request may be further off by its
 * share of what one run took longer.
 */
export function timesDisagree(left, right, lengths) {
  const part = Math.min(1, ...[[left, lengths.left], [right, lengths.right]].map(([seconds, run]) => (run > 0 ? Math.abs(seconds) / run : 1)));
  return Math.abs(left - right) > TIME_PLAY + part * Math.abs(lengths.left - lengths.right);
}

/**
 * Whether two events are in another order or at another distance in the other run. `requests` holds
 * how far the requests that carried them are apart in the two runs.
 */
export function gapsDisagree(left, right, requests) {
  const [low, high] = [Math.min(left, right), Math.max(left, right)];
  const isTurned = (high >= APART && low <= 0) || (low <= -APART && high >= 0);
  return isTurned || high - low > SPAN_PLAY + Math.abs(requests.left - requests.right);
}

/**
 * Whether two spans are not the same thing measured twice. They are when they are as long, or when
 * each is as long as the time between the same two `moments` of its run.
 */
export function spansDisagree(left, right, moments) {
  if (Math.min(left, right) === 0 && Math.max(left, right) >= APART) return true;
  if (Math.abs(left - right) <= SPAN_PLAY) return false;
  const fits = (side, span, from, to) => Math.abs(to[side] - from[side] - span) <= SPAN_PLAY;
  return !moments.some((from) => moments.some((to) => fits('left', left, from, to) && fits('right', right, from, to)));
}
