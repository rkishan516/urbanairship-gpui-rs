#!/usr/bin/env node
// Runs flows with the Web SDK and with this SDK and says where their requests differ.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { endBrowserOf } from '../web-reference/lib/cdp.mjs';
import { readRecording } from '../web-reference/lib/recording.mjs';
import { compare, nothingCompared, renderText } from '../web-reference/wirediff.mjs';
import { exitCode, flowLine, languageOf, refusedIn, runProblem } from './lib/outcome.mjs';
import { allowListFrom, builtPrograms, cargoBuild, chosenFlows, flowsFrom, parseArguments, programsToBuild, USAGE, UsageError } from './lib/plan.mjs';
import { Processes } from './lib/processes.mjs';

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const DRIVE = here('../web-reference/drive.mjs');
const RUN_LIMIT_MS = 180000;
/** The file that shows that a directory is an output of this tool. */
const SUMMARY = 'wire-parity.json';
/** Holds the browser profiles and the storage of our clients while the tool runs. */
const KEPT = 'kept';

const readJson = (file) => JSON.parse(readFileSync(file, 'utf8'));

/** Set here, so that the key and the token of a real project in the environment never reach a run. */
export const flowEnvironment = (url) => ({
  AIRSHIP_APP_KEY: 'mockAppKey000000000000',
  AIRSHIP_TOKEN: 'mock-app-token',
  AIRSHIP_SITE: url,
  TEST_USER: 'user-1',
});

/** How each program is started. */
const programsFrom = ({ mockServer, liveCheck, sceneShot }) => ({
  mock: ({ scene, scene_event: event }, record) => ({
    file: mockServer,
    args: [...(scene ? ['--scene', scene] : []), ...(event ? ['--scene-event', event] : []), ...(record ? ['--record', record] : [])],
  }),
  web: ({ flow, out, kept, language }) => ({
    file: process.execPath,
    args: [DRIVE, '--flow', flow, '--out', out, '--profile', kept, '--language', language],
  }),
  ours: ({ flow, out, kept }) => ({ file: liveCheck, args: ['--flow', flow, '--out', out, '--storage', kept] }),
  window: ({ flow, out, url }) => ({ file: sceneShot, args: ['--mock', url, '--flow', flow, '--out', out] }),
});

/** Removes a directory and says whether it is gone. Windows holds the files of an ended browser for a while. */
function remove(directory) {
  try {
    rmSync(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
    return true;
  } catch {
    return false;
  }
}

/** The flows whose reports an earlier run left in `out`, without those of this run. */
const flowsLeftIn = (out, ranNow) =>
  readdirSync(out).filter((name) => ![...ranNow, 'language', KEPT].includes(name) && ['web', 'ours'].some((side) => existsSync(join(out, name, side))));

const sentSomething = (lines) => nothingCompared(compare(lines, lines)) === null;

/** Runs the flows one after another, prints a line for each, and returns the exit code of the tool. */
export async function compareFlows({ flows, allowFor, out, programs, print, processes = new Processes() }) {
  const started = Date.now();

  /** Runs every run of a flow with one client and returns what the last one sent, or a problem. */
  const runSide = async (side, flow, language) => {
    const directory = join(out, flow.name, side);
    // The name is new each time, because the files of the run before may still be held.
    const kept = join(out, KEPT, `${flow.name}-${side}-${process.pid}-${started}`);
    const drawn = side === 'ours' && flow.window;
    // The client that draws the scene records nothing, so its server does.
    const record = drawn ? join(directory, '1', 'requests.jsonl') : undefined;
    mkdirSync(record ? dirname(record) : directory, { recursive: true });
    const server = await processes.serve({ ...programs.mock(flow, record), log: join(directory, 'mock.log') });
    try {
      let last;
      let sentBefore = false;
      for (const [index, file] of flow.runs.entries()) {
        if (index > 0) await processes.pause(flow.pause_ms ?? 0);
        last = join(directory, String(index + 1));
        const program = programs[drawn ? 'window' : side]({ flow: file, out: last, kept, language, url: server.url, record });
        const ended = await processes.run({
          ...program,
          env: { ...flowEnvironment(server.url), ...program.env },
          log: join(directory, `run-${index + 1}.log`),
          limitMs: RUN_LIMIT_MS,
        });
        if (side === 'web' && ended.cut) endBrowserOf(kept);
        const dead = server.endedBy();
        if (dead !== undefined) return { problem: `${side}: the mock server ended with code ${dead} before the flow did` };
        const result = join(last, 'result.json');
        const told = existsSync(result) ? readJson(result) : null;
        if (told && drawn) told.problems = refusedIn(readRecording(record));
        const problem = runProblem(ended, told, flow.may_fail);
        if (problem) return { problem: `${side}, run ${index + 1}: ${problem}` };
        if (index + 1 < flow.runs.length) sentBefore ||= sentSomething(readRecording(join(last, 'requests.jsonl')));
      }
      return { lines: readRecording(join(last, 'requests.jsonl')), sentBefore };
    } finally {
      await server.stop();
    }
  };

  const outcomes = [];
  const earlier = flowsLeftIn(out, flows.map((flow) => flow.name));
  const seen = new Set();
  const needed = new Set();
  let language;
  let webSdk;
  try {
    remove(join(out, KEPT));
    remove(join(out, 'language'));
    const probe = await runSide('ours', { name: 'language', runs: [here('flows/create.json')] });
    if (probe.problem) throw new Error(`the language of our client is unknown: ${probe.problem}`);
    language = languageOf(probe.lines);
    print(`both clients speak ${language}`);

    for (const flow of flows) {
      const directory = join(out, flow.name);
      if (!remove(directory)) throw new Error(`cannot empty ${directory}`);
      const [web, ours] = await Promise.all([runSide('web', flow, language), runSide('ours', flow, language)]);
      const outcome = { name: flow.name, problem: web.problem ?? ours.problem };
      if (!outcome.problem) {
        const allow = allowFor(flow.name);
        const report = compare(web.lines, ours.lines, { allow, names: { left: 'Web SDK', right: 'this SDK' } });
        writeFileSync(join(directory, 'wirediff.txt'), renderText(report));
        writeFileSync(join(directory, 'wirediff.json'), `${JSON.stringify(report, null, 2)}\n`);
        // With kept storage a client can have nothing to send. An earlier run shows that it does send.
        // Two quiet clients do the same. When only one is quiet, what the other one sent has to be open.
        const bothQuiet = !sentSomething(web.lines) && !sentSomething(ours.lines);
        const isQuiet = web.sentBefore && ours.sentBefore && (bothQuiet || report.open > 0);
        const nothing = isQuiet ? null : nothingCompared(report);
        Object.assign(outcome, nothing ? { problem: nothing } : { open: report.open, covered: report.covered });
        for (const entry of allow) {
          seen.add(entry);
          if (!report.unused_allow.includes(entry)) needed.add(entry);
        }
        webSdk ??= web.lines.map((line) => line.body?.channel?.web?.web_sdk_version).find(Boolean);
      }
      outcomes.push(outcome);
      print(flowLine(outcome));
    }
  } finally {
    await processes.endAll();
    if (!remove(join(out, KEPT))) print(`Windows still holds files in ${join(out, KEPT)}. The next run removes them`);
    writeFileSync(join(out, SUMMARY), `${JSON.stringify({ web_sdk: webSdk ?? null, language: language ?? null, flows: outcomes, earlier }, null, 2)}\n`);
  }
  for (const entry of seen) if (!needed.has(entry)) print(`this entry of the allow list accepted nothing: ${JSON.stringify(entry)}`);
  if (earlier.length > 0) print(`not run this time, so the reports are from an earlier run: ${earlier.join(', ')}`);
  return exitCode(outcomes);
}

/** Makes sure that a run replaces nothing but the output of an earlier run. */
function claim(out) {
  mkdirSync(out, { recursive: true });
  if (readdirSync(out).length > 0 && !existsSync(join(out, SUMMARY))) {
    throw new UsageError(`${out} holds files that are not an output of this tool`);
  }
  writeFileSync(join(out, SUMMARY), '{}\n');
}

function build(names) {
  if (names.length === 0) return {};
  const { status, stdout, error } = spawnSync('cargo', cargoBuild(names), {
    cwd: here('../..'),
    encoding: 'utf8',
    maxBuffer: 2 ** 30,
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  if (error || status !== 0) throw new Error(`cargo could not build the programs${error ? `: ${error.message}` : ''}`);
  return builtPrograms(stdout, names);
}

async function main(argv) {
  const print = (line) => process.stdout.write(`${line}\n`);
  const processes = new Processes();
  let interrupted = false;
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(signal, () => {
      interrupted = true;
      processes.endAll();
    });
  }
  try {
    const options = parseArguments(argv);
    if (options.help) {
      print(USAGE.trimEnd());
      return 0;
    }
    const file = here('flows.json');
    const flows = flowsFrom(readJson(file), dirname(file));
    if (options.list) {
      for (const flow of flows) print(`${flow.name.padEnd(24)} ${flow.covers}${flow.left_out ? `\n${' '.repeat(25)}left out: ${flow.left_out}` : ''}`);
      return 0;
    }
    const chosen = chosenFlows(flows, options.flows);
    const allowFor = allowListFrom(readJson(options.allow ?? here('allow.json')), flows);
    const out = resolve(options.out);
    claim(out);
    const given = Object.fromEntries(['mockServer', 'liveCheck', 'sceneShot'].filter((name) => options[name]).map((name) => [name, options[name]]));
    const programs = programsFrom({ ...build(programsToBuild(chosen, given)), ...given });
    return await compareFlows({ flows: chosen, allowFor, out, programs, print, processes });
  } catch (error) {
    if (interrupted) return 130;
    process.stderr.write(`${error.message}\n${error instanceof UsageError ? `\n${USAGE}` : ''}`);
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await main(process.argv.slice(2));
}
