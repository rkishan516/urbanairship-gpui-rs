import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Processes } from '../lib/processes.mjs';

const node = (source) => ({ file: process.execPath, args: ['-e', source] });
const STAY = 'setInterval(() => {}, 1000)';
const ANSWER = `console.log('url               http://127.0.0.1:4711'); ${STAY}`;

function inDirectory(body) {
  return async () => {
    const directory = mkdtempSync(join(tmpdir(), 'wire-parity-'));
    const processes = new Processes();
    try {
      await body(processes, join(directory, 'log.txt'));
    } finally {
      await processes.endAll();
      rmSync(directory, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
    }
  };
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function until(condition, what) {
  for (let waited = 0; waited < 10000; waited += 50) {
    if (condition()) return;
    await new Promise((done) => setTimeout(done, 50));
  }
  assert.fail(`waited ten seconds for ${what}`);
}

test('a program gets its environment, and its output goes into the log', inDirectory(async (processes, log) => {
  const ended = await processes.run({ ...node("console.log(process.env.GREETING); console.error('oops'); process.exit(3)"), env: { GREETING: 'hello' }, log, limitMs: 10000 });
  assert.deepEqual(ended, { code: 3, cut: null });
  assert.match(readFileSync(log, 'utf8'), /hello[\s\S]*oops/);
}));

test('a program that takes too long is ended together with what it started', inDirectory(async (processes, log) => {
  const parent = `const { spawn } = require('node:child_process');
    const child = spawn(process.execPath, ['-e', '${STAY}'], { stdio: 'ignore' });
    console.log('child ' + child.pid); ${STAY}`;
  const ended = await processes.run({ ...node(parent), log, limitMs: 1500 });
  assert.equal(ended.cut, 'did not end in time');
  const child = Number(/child (\d+)/.exec(readFileSync(log, 'utf8'))[1]);
  await until(() => !alive(child), 'the child to end');
}));

test('a server has an address before anything runs against it, and is gone after stop', inDirectory(async (processes, log) => {
  const server = await processes.serve({ ...node(ANSWER), log });
  assert.equal(server.url, 'http://127.0.0.1:4711');
  assert.equal(alive(server.pid), true);
  await server.stop();
  assert.equal(alive(server.pid), false);
}));

test('a server that ends before it has an address is an error with its output', inDirectory(async (processes, log) => {
  await assert.rejects(processes.serve({ ...node("console.error('cannot use scene.json'); process.exit(1)"), log }), /cannot use scene.json/);
}));

test('a program that does not exist is an error that names it', inDirectory(async (processes, log) => {
  await assert.rejects(processes.run({ file: 'no-such-program', args: [], log, limitMs: 1000 }), /no-such-program/);
  await assert.rejects(processes.serve({ file: 'no-such-program', args: [], log }), /no-such-program/);
}));

test('ending everything ends servers, programs and pauses, and nothing starts after that', inDirectory(async (processes, log) => {
  const server = await processes.serve({ ...node(ANSWER), log });
  const running = processes.run({ ...node(STAY), log: `${log}.2`, limitMs: 60000 });
  const pause = assert.rejects(processes.pause(60000), { name: 'AbortError' });
  await processes.endAll();
  assert.equal(alive(server.pid), false);
  assert.equal((await running).cut, 'was stopped');
  await pause;
  await assert.rejects(processes.run({ ...node(''), log, limitMs: 1000 }), { name: 'AbortError' });
}));

test('a server ends although the system cannot start the program that ends a tree', { skip: process.platform !== 'win32' }, inDirectory(async (processes, log) => {
  const server = await processes.serve({ ...node(ANSWER), log });
  const path = process.env.PATH;
  process.env.PATH = '';
  try {
    server.stop();
    await until(() => !alive(server.pid), 'the server to end');
  } finally {
    process.env.PATH = path;
    if (alive(server.pid)) process.kill(server.pid);
  }
}));
