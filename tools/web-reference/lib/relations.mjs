// What still says something about an id or a time after its value is known to differ from run to
// run: which ids of the two runs stand for each other, and how far a time is from its request.

/** Above this, two times or spans are not the two clients doing the same thing at another speed. */
export const FAR_APART = 60;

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
 * When a recording began, in seconds since 1970. The clock of the server says it. A recording
 * whose answers have no date is measured by `sent`, the times it holds with the requests they
 * were in, of which most have to be right.
 */
export function startOf(lines, sent) {
  const start = (line, seconds) => seconds - (line.t_ms ?? 0) / 1000;
  const dated = lines.filter((line) => line.response_headers?.date).map((line) => start(line, secondsOf(line.response_headers.date)));
  const known = (dated.length > 0 ? dated : sent.map(({ line, value }) => start(line, secondsOf(value)))).filter(Number.isFinite);
  return known.length > 0 ? median(known) : 0;
}

/** How far a time is from its request, in words that are the same for times that are alike. */
export function distance(seconds) {
  const far = Math.abs(seconds);
  if (far < FAR_APART) return 'at its request';
  const [unit, length] = [['days', 86400], ['hours', 3600], ['minutes', 60]].find(([, size]) => far >= 2 * size) ?? ['minutes', 60];
  return `${Math.round(far / length)} ${unit} ${seconds < 0 ? 'before' : 'after'} its request`;
}

/** Whether only one of two spans was measured, or both in different units. */
export function spansDisagree(left, right) {
  const [short, long] = [Number(left), Number(right)].sort((a, b) => a - b);
  return long - short > FAR_APART || (long - short >= 1 && short < long / 10);
}
