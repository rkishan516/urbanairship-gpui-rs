// The flow file: what the app does with the SDK, in terms that both SDKs have.

import { readFileSync } from 'node:fs';

const oneOf = (...forms) => ({ forms });

/**
 * Every op of the shared format, with the members a step of it must have. An op with `oneOf` has
 * several forms, and a step has the members of exactly one of them.
 */
export const SHARED_OPS = {
  'privacy.enable': ['features'],
  'privacy.disable': ['features'],
  data_collection: ['enabled'],
  create: [],
  'contact.reset': [],
  'contact.identify': ['id'],
  'contact.tags': oneOf(['group'], ['groups']),
  'contact.attributes': [],
  'contact.subscriptions': ['scope'],
  'locale.set': ['language', 'country'],
  'channel.tags': oneOf(['group'], ['groups']),
  'channel.attributes': [],
  'channel.subscriptions': [],
  'channel.id': ['save_as'],
  'iaa.paused': ['value'],
  'iaa.display_delegate': ['ready'],
  screen: ['name'],
  event: ['name'],
  identifiers: [],
  'flag.get': ['name'],
  'flag.interaction': ['name'],
  'preference_center.list': [],
  'preference_center.get': ['id'],
  wait: ['ms'],
  wait_for: ['what'],
  shot: ['name'],
  click: oneOf(['text'], ['at']),
  drag: oneOf(['from', 'to'], ['points']),
  wheel: ['at'],
  type: ['label', 'text'],
  key: ['key'],
};

/** Ops that only this runner knows. A flow that uses one cannot be run by the other tools. */
export const WEB_ONLY_OPS = {
  'web.eval': ['expression'],
};

const OPS = { ...SHARED_OPS, ...WEB_ONLY_OPS };

const numbers = (value, count) => Array.isArray(value) && value.length === count && value.every((each) => typeof each === 'number');
const POINT = { looks: '[x, y]', fits: (value) => numbers(value, 2) };
const POINTS = {
  looks: 'a list of two or more [x, y, ms]',
  fits: (value) => Array.isArray(value) && value.length >= 2 && value.every((each) => numbers(each, 3)),
};
const COUNT = { looks: 'a whole number from 1', fits: (value) => Number.isInteger(value) && value >= 1 };
const NUMBER = { looks: 'a number', fits: (value) => typeof value === 'number' };
const TIME = { looks: 'a number from 0', fits: (value) => typeof value === 'number' && value >= 0 };

/** What the members of the steps for the mouse look like. */
const SHAPES = {
  click: { at: POINT },
  drag: { from: POINT, to: POINT, points: POINTS, steps: COUNT, step_ms: TIME, hold_ms: TIME },
  wheel: { at: POINT, dx: NUMBER, dy: NUMBER },
};

export const KEYS = ['Escape', 'Enter', 'Tab', 'ArrowLeft', 'ArrowRight', 'Space'];
const WAIT_FOR = ['idle', 'scene', 'no_scene'];
const SITES = ['eu', 'us'];

/**
 * Reads a flow file and fills in `${NAME}` from `env`. Throws one error that lists every name that
 * is missing, every unknown op and every step that lacks a member, so that nothing starts on a
 * flow that cannot finish.
 */
export function loadFlow(file, env) {
  let parsed;
  try {
    parsed = JSON.parse(readFileSync(file, 'utf8'));
  } catch (error) {
    throw new Error(`${file}: ${error.message}`);
  }
  return resolveFlow(parsed, env);
}

export function resolveFlow(parsed, env) {
  const missing = new Set();
  const flow = substitute(parsed, env, missing);
  if (missing.size > 0) {
    throw new Error(`the flow needs these environment variables, which are not set: ${[...missing].join(', ')}`);
  }
  const problems = [];
  if (typeof flow.name !== 'string' || !flow.name) problems.push('"name" is missing');
  const config = flow.config ?? {};
  for (const member of ['app_key', 'token', 'site']) {
    if (typeof config[member] !== 'string' || !config[member]) problems.push(`config.${member} is missing`);
  }
  if (typeof config.site === 'string' && !SITES.includes(config.site) && !isHttpUrl(config.site)) {
    problems.push(`config.site is "${config.site}", which is not eu, us or the base URL of a mock server`);
  }
  if (!Array.isArray(flow.steps)) problems.push('"steps" is not a list');
  for (const [index, step] of (Array.isArray(flow.steps) ? flow.steps : []).entries()) {
    const op = step?.op;
    if (!(op in OPS)) {
      problems.push(`step ${index}: unknown op "${op}"`);
      continue;
    }
    problems.push(...memberProblems(step).map((problem) => `step ${index} (${op}): ${problem}`));
    if (op === 'wait_for' && !WAIT_FOR.includes(step.what)) {
      problems.push(`step ${index} (wait_for): "what" is "${step.what}", which is not ${WAIT_FOR.join(', ')}`);
    }
    if (op === 'key' && !KEYS.includes(step.key)) {
      problems.push(`step ${index} (key): "${step.key}" is not one of ${KEYS.join(', ')}`);
    }
  }
  if (problems.length > 0) throw new Error(`the flow cannot be run: ${problems.join('; ')}`);
  return flow;
}

function memberProblems(step) {
  const has = (member) => step[member] !== undefined;
  const needed = OPS[step.op];
  const problems = [];
  if (needed.forms) {
    const used = needed.forms.filter((form) => form.some(has));
    if (used.length !== 1 || !used[0].every(has)) {
      const forms = needed.forms.map((form) => form.map((member) => `"${member}"`).join(' and '));
      problems.push(`needs either ${forms.join(', or ')}`);
    }
  } else {
    problems.push(...needed.filter((member) => !has(member)).map((member) => `"${member}" is missing`));
  }
  for (const [member, shape] of Object.entries(SHAPES[step.op] ?? {})) {
    if (has(member) && !shape.fits(step[member])) problems.push(`"${member}" is not ${shape.looks}`);
  }
  return problems;
}

function isHttpUrl(text) {
  try {
    return ['http:', 'https:'].includes(new URL(text).protocol);
  } catch {
    return false;
  }
}

function substitute(value, env, missing) {
  if (typeof value === 'string') {
    return value.replace(/\$\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (whole, name) => {
      if (env[name] === undefined || env[name] === '') {
        missing.add(name);
        return whole;
      }
      return env[name];
    });
  }
  if (Array.isArray(value)) return value.map((member) => substitute(member, env, missing));
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.entries(value).map(([name, member]) => [name, substitute(member, env, missing)]),
    );
  }
  return value;
}

/**
 * The options the harness page hands to the SDK. `extra` is merged over them, one level deep
 * inside `components`, for options that the flow format has no member for.
 */
export function sdkOptions(config, extra = {}) {
  const options = {
    appKey: config.app_key,
    token: config.token,
    appVersion: config.app_version,
  };
  if (config.enabled_features !== undefined) options.enabledFeatures = config.enabled_features;
  const automation = config.in_app_automation;
  if (automation !== undefined) {
    options.components = {
      inAppAutomation: { enabled: automation.enabled, startInPausedState: automation.start_paused },
    };
  }
  options.debug = false;
  for (const [name, value] of Object.entries(extra)) {
    if (name === 'components' && value && typeof value === 'object') {
      options.components = { ...options.components };
      for (const [component, settings] of Object.entries(value)) {
        options.components[component] = { ...options.components[component], ...settings };
      }
    } else {
      options[name] = value;
    }
  }
  return options;
}
