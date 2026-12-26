// The programs of a run. Each is known from its start to its end, so that none is left behind.

import { spawn, spawnSync } from 'node:child_process';
import { closeSync, openSync, readFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

const SERVER_START_MS = 30000;
const TREE_END_MS = 10000;

export class Processes {
  #running = new Map();
  #stopping = new AbortController();

  /**
   * Runs a program to its end, or ends it with all it started after `limitMs`. `cut` says why it
   * did not end by itself, or is null.
   */
  async run({ limitMs, ...program }) {
    const { child, ended } = this.#start(program);
    let cut = null;
    const timer = setTimeout(() => {
      cut = 'did not end in time';
      endTree(child);
    }, limitMs);
    try {
      const code = await ended;
      return { code, cut: this.#stopping.signal.aborted ? 'was stopped' : cut };
    } finally {
      clearTimeout(timer);
    }
  }

  async pause(ms) {
    await sleep(ms, undefined, { signal: this.#stopping.signal });
  }

  /** Starts a server and resolves once it has printed its address, in a line that begins with "url". */
  async serve(program) {
    const { child, ended } = this.#start(program);
    let code;
    ended.then((value) => (code = value), (error) => (code = error));
    for (let waited = 0; waited < SERVER_START_MS; waited += 50) {
      const printed = readFileSync(program.log, 'utf8');
      const url = /^url\s+(\S+)$/m.exec(printed)?.[1];
      if (url) {
        // The code of a server that ended without being asked to.
        const endedBy = () => (code instanceof Error ? code.message : code);
        return { url, pid: child.pid, endedBy, stop: () => this.#end(child) };
      }
      if (code instanceof Error) throw code;
      if (code !== undefined) throw new Error(`${program.file} ended with code ${code}: ${printed.trim()}`);
      await sleep(50);
    }
    await this.#end(child);
    throw new Error(`${program.file} named no address within ${SERVER_START_MS / 1000} seconds`);
  }

  /** Ends every program that still runs, and lets no other start. */
  async endAll() {
    this.#stopping.abort();
    await Promise.all([...this.#running.keys()].map((child) => this.#end(child)));
  }

  #start({ file, args, env, log }) {
    this.#stopping.signal.throwIfAborted();
    const output = openSync(log, 'w');
    // A process group of its own lets a system other than Windows end a program with its children.
    const detached = process.platform !== 'win32';
    const child = spawn(file, args, { env: { ...process.env, ...env }, stdio: ['ignore', output, output], windowsHide: true, detached });
    closeSync(output);
    const ended = new Promise((resolve, reject) => {
      child.on('error', reject);
      child.on('exit', resolve);
    });
    this.#running.set(child, ended);
    const forget = () => this.#running.delete(child);
    ended.then(forget, forget);
    return { child, ended };
  }

  async #end(child) {
    const ended = this.#running.get(child);
    if (!ended) return;
    endTree(child);
    await ended.catch(() => {});
  }
}

function endTree(child) {
  if (child.pid === undefined) return;
  if (process.platform === 'win32') {
    const { status } = spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', timeout: TREE_END_MS });
    // A system short of memory cannot start another program. Without this the caller waits for ever.
    if (status !== 0) child.kill();
    return;
  }
  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    // It ended by itself in the meantime.
  }
}
