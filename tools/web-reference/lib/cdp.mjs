// Starts a headless Microsoft Edge and talks to it over the DevTools protocol.

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const EDGE_PATHS = [
  process.env.WEB_REFERENCE_EDGE,
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
  '/usr/bin/microsoft-edge',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
];

export function findEdge() {
  const found = EDGE_PATHS.find((path) => path && existsSync(path));
  if (!found) {
    throw new Error('Microsoft Edge was not found. Set WEB_REFERENCE_EDGE to msedge.exe');
  }
  return found;
}

/**
 * One DevTools connection to the browser. Sessions of single targets share its socket, and
 * `sessionId` tells them apart.
 */
export class Connection {
  #socket;
  #nextId = 1;
  #pending = new Map();
  #listeners = new Set();
  #closed = false;

  static async open(url) {
    const socket = new WebSocket(url);
    await new Promise((resolve, reject) => {
      socket.addEventListener('open', resolve, { once: true });
      socket.addEventListener(
        'error',
        (event) => reject(new Error(`cannot connect to ${url}: ${event.message ?? 'error'}`)),
        { once: true },
      );
    });
    return new Connection(socket);
  }

  constructor(socket) {
    this.#socket = socket;
    socket.addEventListener('message', (event) => this.#receive(JSON.parse(event.data)));
    socket.addEventListener('close', () => this.#fail(new Error('the browser closed the connection')));
  }

  #receive(message) {
    if (message.id !== undefined) {
      const waiting = this.#pending.get(message.id);
      this.#pending.delete(message.id);
      if (!waiting) return;
      if (message.error) {
        const error = new Error(`${waiting.method}: ${message.error.message}`);
        error.code = message.error.code;
        waiting.reject(error);
      } else {
        waiting.resolve(message.result);
      }
      return;
    }
    for (const listener of this.#listeners) {
      try {
        listener(message.method, message.params, message.sessionId);
      } catch (error) {
        process.stderr.write(`listener for ${message.method} failed: ${error.stack}\n`);
      }
    }
  }

  #fail(error) {
    this.#closed = true;
    for (const waiting of this.#pending.values()) waiting.reject(error);
    this.#pending.clear();
  }

  /** Sends a command and resolves with its result. */
  send(method, params = {}, sessionId = undefined) {
    if (this.#closed) return Promise.reject(new Error(`${method}: the connection is closed`));
    const id = this.#nextId++;
    const message = { id, method, params };
    if (sessionId) message.sessionId = sessionId;
    return new Promise((resolve, reject) => {
      this.#pending.set(id, { resolve, reject, method });
      this.#socket.send(JSON.stringify(message));
    });
  }

  /** Calls `listener(method, params, sessionId)` for every event. Returns how to stop that. */
  on(listener) {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  close() {
    this.#closed = true;
    this.#socket.close();
  }
}

/**
 * A running Edge with an open DevTools connection. `stop` ends the browser and everything it
 * started, and resolves when they are gone. It may be called more than once.
 *
 * `resolverRules` goes to `--host-resolver-rules`, the second lock on a mock run: a request that
 * slipped past the interception still finds no address.
 */
export async function launchEdge({ profileDir, width, height, resolverRules, extraArgs = [] }) {
  const edge = findEdge();
  mkdirSync(profileDir, { recursive: true });
  // A kept profile still names the port of the browser that used it before.
  rmSync(portFileOf(profileDir), { force: true });
  const args = [
    '--headless=new',
    '--remote-debugging-port=0',
    `--user-data-dir=${profileDir}`,
    `--window-size=${width},${height}`,
    '--force-device-scale-factor=1',
    // With its usual caches Edge leaves the SDK's scripts in the profile, as they came and compiled.
    '--disk-cache-size=1',
    '--v8-cache-options=none',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-background-networking',
    '--disable-component-update',
    '--disable-sync',
    '--disable-extensions',
    '--disable-default-apps',
    '--mute-audio',
    '--disable-features=msEdgeSidebarV2,Translate,OptimizationHints,MediaRouter',
    ...(resolverRules ? [`--host-resolver-rules=${resolverRules}`] : []),
    ...extraArgs,
    'about:blank',
  ];
  const child = spawn(edge, args, { stdio: ['ignore', 'ignore', 'pipe'], windowsHide: true });
  let stderr = '';
  child.stderr.on('data', (chunk) => {
    stderr = (stderr + chunk).slice(-4000);
  });
  child.on('error', (error) => {
    stderr += `\n${error.message}`;
  });

  let connection;
  let pid;
  let stopping;
  // Edge takes ten seconds and more to close when asked to, and its helper processes outlive it.
  // The profile is thrown away, so the browser is ended at once, with everything it started.
  const stop = () => {
    stopping ??= (async () => {
      connection?.close();
      if (pid !== undefined) {
        // Every helper process is a child of the browser process, so ending its tree ends them all.
        endTree(pid);
        if (!(await gone(pid, 10000))) throw new Error(`Edge process ${pid} did not end`);
        return;
      }
      endBrowserOf(profileDir);
    })();
    return stopping;
  };

  try {
    const endpoint = await devtoolsEndpoint(profileDir, () => stderr);
    connection = await Connection.open(endpoint);
    const { processInfo } = await connection.send('SystemInfo.getProcessInfo');
    pid = processInfo.find((process) => process.type === 'browser')?.id;
    if (pid === undefined) throw new Error('Edge did not name its browser process');
    return { pid, connection, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}

/** The file in which Edge writes the port and the path of its DevTools connection. */
const portFileOf = (profileDir) => join(profileDir, 'DevToolsActivePort');

async function devtoolsEndpoint(profileDir, stderr) {
  const file = portFileOf(profileDir);
  for (let waited = 0; waited < 30000; waited += 50) {
    if (existsSync(file)) {
      const [port, path] = readFileSync(file, 'utf8').split('\n');
      if (port && path) return `ws://127.0.0.1:${port.trim()}${path.trim()}`;
    }
    await sleep(50);
  }
  throw new Error(`Edge opened no DevTools port within 30 seconds: ${stderr()}`);
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
}

async function gone(pid, withinMs) {
  for (let waited = 0; waited < withinMs; waited += 50) {
    if (!alive(pid)) return true;
    await sleep(50);
  }
  return !alive(pid);
}

function endTree(pid) {
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' });
    return;
  }
  try {
    process.kill(pid, 'SIGKILL');
  } catch {
    // It ended by itself in the meantime.
  }
}

/**
 * Ends the browser that uses a profile, for a caller that has no process id. The process that
 * `launchEdge` started is not the browser: on Windows it hands over to a second one and ends.
 */
export function endBrowserOf(profileDir) {
  for (const each of processesUsing(profileDir)) endTree(each);
}

/** Process ids of the Edge processes whose command line names `profileDir`. */
function processesUsing(profileDir) {
  const wanted = normalise(profileDir);
  const listed =
    process.platform === 'win32'
      ? spawnSync(
          'powershell.exe',
          [
            '-NoProfile',
            '-NonInteractive',
            '-Command',
            "Get-CimInstance Win32_Process -Filter \"Name='msedge.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }",
          ],
          { encoding: 'utf8' },
        )
      : spawnSync('ps', ['-eo', 'pid=,args='], { encoding: 'utf8' });
  return (listed.stdout ?? '')
    .split('\n')
    .map((line) => line.trim().match(/^(\d+)\s+(.*)$/))
    .filter((match) => match && normalise(match[2]).includes(wanted))
    .map((match) => Number(match[1]));
}

function normalise(path) {
  return path.replaceAll('\\', '/').toLowerCase();
}
