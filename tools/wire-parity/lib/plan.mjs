// What is run and what is accepted: the arguments, the list of flows, the allow list and the
// programs.

import { resolve } from 'node:path';
import { allowEntries } from '../../web-reference/wirediff.mjs';

export const USAGE = `usage: node wire-parity.mjs --out DIR [options] [FLOW...]

Runs each flow with the Web SDK and with this SDK, each against a mock server of its own, and
compares the requests of the two. Without a FLOW it runs every flow that is not left out.

  --out DIR            where the outputs go, one directory per flow
  --allow FILE         the differences that are known and accepted (default: allow.json of the tool)
  --live-check FILE    a built live_check (default: cargo builds it)
  --scene-shot FILE    a built scene_shot (default: cargo builds it)
  --mock-server FILE   a built airship-mock-server (default: cargo builds it)
  --list               print the flows
  --help               print this text

Exit code 0: no difference is open. 1: differences are open. 2: the tool or a flow could not run.
`;

export class UsageError extends Error {}

const VALUES = { '--out': 'out', '--allow': 'allow', '--live-check': 'liveCheck', '--scene-shot': 'sceneShot', '--mock-server': 'mockServer' };
const SWITCHES = { '--list': 'list', '--help': 'help', '-h': 'help' };

export function parseArguments(argv) {
  const options = { flows: [] };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument in SWITCHES) {
      options[SWITCHES[argument]] = true;
    } else if (argument in VALUES) {
      const name = VALUES[argument];
      if (name in options) throw new UsageError(`${argument} is given twice`);
      index += 1;
      if (argv[index] === undefined || argv[index].startsWith('--')) throw new UsageError(`${argument} needs a value`);
      options[name] = argv[index];
    } else if (argument.startsWith('-')) {
      throw new UsageError(`unknown option "${argument}"`);
    } else {
      options.flows.push(argument);
    }
  }
  if (!options.help && !options.list && !options.out) throw new UsageError('--out DIR is missing');
  return options;
}

const text = (value) => typeof value === 'string' && value.trim() !== '';
const MEMBERS = {
  name: [(value) => text(value) && /^[a-z0-9]+(-[a-z0-9]+)*$/.test(value), '"name" is not in lower case with hyphens'],
  covers: [text, '"covers" is missing'],
  runs: [(value) => Array.isArray(value) && value.length > 0 && value.every(text), '"runs" names no flow file'],
  scene: [(value) => value === undefined || text(value), '"scene" is not a file'],
  scene_event: [(value) => value === undefined || text(value), '"scene_event" is not the name of an event'],
  window: [(value) => value === undefined || value === true, '"window" is not true'],
  pause_ms: [(value) => value === undefined || value >= 0, '"pause_ms" is not a time'],
  may_fail: [(value) => value === undefined || (Array.isArray(value) && value.every(text)), '"may_fail" is not a list of ops'],
  left_out: [(value) => value === undefined || text(value), '"left_out" gives no reason'],
};

/** Checks a list of flows and returns it with absolute paths. `base` is the list's directory. */
export function flowsFrom(parsed, base) {
  if (!Array.isArray(parsed?.flows)) throw new UsageError('a list of flows is an object with a list named "flows"');
  const names = new Set();
  return parsed.flows.map((flow, index) => {
    const refuse = (problem) => {
      throw new UsageError(`flow ${index + 1}${flow?.name ? ` (${flow.name})` : ''}: ${problem}`);
    };
    for (const member of Object.keys(flow)) if (!(member in MEMBERS)) refuse(`unknown member "${member}"`);
    for (const [member, [fits, problem]] of Object.entries(MEMBERS)) if (!fits(flow[member])) refuse(problem);
    if (names.has(flow.name)) refuse('the name is used twice');
    names.add(flow.name);
    if (flow.window && !flow.scene) refuse('it has a window and no scene to show in it');
    if (flow.window && flow.runs.length > 1) refuse('a client with a window keeps nothing for a second run');
    const found = { ...flow, runs: flow.runs.map((file) => resolve(base, file)) };
    if (flow.scene) found.scene = resolve(base, flow.scene);
    return found;
  });
}

export function chosenFlows(flows, wanted) {
  if (wanted.length === 0) return flows.filter((flow) => !flow.left_out);
  return wanted.map((name) => {
    const flow = flows.find((candidate) => candidate.name === name);
    if (!flow) throw new UsageError(`no flow is called "${name}". There are ${flows.map((each) => each.name).join(', ')}`);
    return flow;
  });
}

function withoutExcept(entry) {
  const { except, ...rest } = entry;
  return rest;
}

/** Checks an allow list and returns which entries count for a flow. */
export function allowListFrom(parsed, flows) {
  const excepted = new Map();
  const isEntry = (entry) => entry && typeof entry === 'object' && !Array.isArray(entry);
  const listed = Array.isArray(parsed?.allow) ? parsed.allow : undefined;
  const everywhere = allowEntries({ allow: listed?.map((entry) => (isEntry(entry) ? withoutExcept(entry) : entry)) });
  everywhere.forEach((entry, index) => {
    const { except = [] } = listed[index];
    const where = `entry ${index + 1} of the allow list`;
    if (!Array.isArray(except) || !except.every(text)) throw new UsageError(`${where}: "except" is not a list of flows`);
    const unknown = except.find((name) => !flows.some((flow) => flow.name === name));
    if (unknown) throw new UsageError(`${where} excepts the flow "${unknown}", which does not exist`);
    excepted.set(entry, except);
  });
  const withoutWindow = allowEntries({ allow: parsed.without_window ?? [] });
  const inFlow = new Map();
  for (const [name, entries] of Object.entries(parsed.flows ?? {})) {
    if (!flows.some((flow) => flow.name === name)) throw new UsageError(`the allow list names the flow "${name}", which does not exist`);
    try {
      inFlow.set(name, allowEntries({ allow: entries }));
    } catch (error) {
      throw new UsageError(`${name}: ${error.message}`);
    }
  }
  const hasWindow = (name) => flows.some((flow) => flow.name === name && flow.window);
  return (name) => [...everywhere.filter((entry) => !excepted.get(entry).includes(name)), ...(hasWindow(name) ? [] : withoutWindow), ...(inFlow.get(name) ?? [])];
}

const PROGRAMS = {
  mockServer: { name: 'airship-mock-server', target: ['-p', 'airship-mock-server', '--bin', 'airship-mock-server'] },
  liveCheck: { name: 'live_check', target: ['-p', 'airship', '--example', 'live_check'] },
  sceneShot: { name: 'scene_shot', target: ['-p', 'airship-gpui', '--example', 'scene_shot'] },
};

/** The programs that the flows need and that `given` does not name. The tool itself asks live_check for its language. */
export function programsToBuild(flows, given) {
  const needed = ['mockServer', 'liveCheck', ...(flows.some((flow) => flow.window) ? ['sceneShot'] : [])];
  return needed.filter((name) => !given[name]);
}

export const cargoBuild = (names) => ['build', ...names.flatMap((name) => PROGRAMS[name].target), '--message-format=json-render-diagnostics'];

/** Where the programs are that `cargo build` names in its messages. */
export function builtPrograms(printed, names) {
  const executables = new Map();
  for (const line of printed.split('\n').filter((each) => each.startsWith('{'))) {
    const message = JSON.parse(line);
    if (message.executable) executables.set(message.target.name, message.executable);
  }
  return Object.fromEntries(names.map((name) => {
    const executable = executables.get(PROGRAMS[name].name);
    if (!executable) throw new Error(`cargo named no program for ${PROGRAMS[name].name}`);
    return [name, executable];
  }));
}
