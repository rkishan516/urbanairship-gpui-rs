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
 * and `mayFail` the ops that may be refused. A request that was refused or lost is a reason of its
 * own, because the comparison would show what follows from it as a difference between the SDKs.
 */
export function runProblem(ended, result, mayFail = []) {
  if (ended.cut) return ended.cut;
  if (![0, 1].includes(ended.code) || !result) return `ended with code ${ended.code}${result ? '' : ' and left no result'}`;
  const failed = result.steps.find((step) => !step.ok && !mayFail.includes(step.op));
  if (failed) return `step ${failed.index} (${failed.op}) failed: ${failed.error}`;
  if (result.error) return result.error;
  if (result.stopped) return result.stopped;
  if (result.sent_at_end?.ok === false) return `the SDK did not send everything: ${result.sent_at_end.error}`;
  const problems = (result.problems ?? []).filter((problem) => !mayFail.includes(problem.op)).map(refusedRequest);
  problems.push(...(result.harness_errors ?? []).map(({ where, error }) => `${where}: ${error}`));
  if (problems.length > 0) return `${problems[0]}${problems.length > 1 ? `, and ${problems.length - 1} more` : ''}`;
  const explained = result.steps.some((step) => !step.ok) || (result.problems ?? []).length > 0;
  return ended.code === 1 && !explained ? 'ended with code 1 and names no reason' : null;
}

/** The requests of a recording that got no good answer, for a client that does not name them itself. */
export const refusedIn = (lines) =>
  lines.filter(({ status }) => status == null || status >= 400).map(({ method, path, status }) => ({ method, path, status }));

function refusedRequest({ op, method, path, status, error }) {
  const where = method ? `${method} ${path}${op ? ` in ${op}` : ''} got ${status ?? 'no answer'}` : op;
  return error ? `${where}: ${error}` : where;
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
