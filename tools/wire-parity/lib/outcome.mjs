// What a run says: whether it counts, the line of its flow, and the exit code of the tool.

/** The language a client registered its channel with, as a tag such as en-US. */
export function languageOf(lines) {
  const registration = lines.find((line) => line.method === 'POST' && line.path === '/api/web-channels');
  if (!registration) throw new Error('the client registered no channel');
  const { locale_language: language, locale_country: country } = registration.body.channel;
  return country ? `${language}-${country}` : language;
}

/**
 * Why a run cannot be compared, or null. `ended` is how the client ended, `result` its result.json
 * and `mayFail` the ops that may be refused. Code 1 alone is no reason: a client also uses it for a
 * refused request, which the comparison shows.
 */
export function runProblem(ended, result, mayFail = []) {
  if (ended.cut) return ended.cut;
  if (![0, 1].includes(ended.code) || !result) return `ended with code ${ended.code}${result ? '' : ' and left no result'}`;
  const failed = result.steps.find((step) => !step.ok && !mayFail.includes(step.op));
  if (failed) return `step ${failed.index} (${failed.op}) failed: ${failed.error}`;
  return result.error ?? null;
}

export function flowLine({ name, open, covered, problem }) {
  const line = (verdict, rest) => `${name.padEnd(24)} ${verdict.padEnd(8)} ${rest}`;
  if (problem) return line('failed', problem);
  return line(open > 0 ? 'differs' : 'ok', `${open} open, ${covered} accepted`);
}

export function exitCode(outcomes) {
  if (outcomes.some((outcome) => outcome.problem)) return 2;
  return outcomes.some((outcome) => outcome.open > 0) ? 1 : 0;
}
