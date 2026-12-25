// The recording format shared by the parity tools: one JSON object per line, one line per request.

import { closeSync, openSync, readFileSync, writeSync } from 'node:fs';

// A server hands a client a token of its own in a member of this name, as the contact token comes.
// A shorter text is not taken for a secret, so that an ordinary word is not cut out of every line.
const SHORTEST_LEARNED = 16;

/** Paths that end with the id of a contact. */
const ABOUT_A_CONTACT = /^\/api\/(?:contacts\/(?:(?:associated_types|disassociate)\/)?|remote-data-contact\/web\/|subscription_lists\/contacts\/)([^/]+)$/;

/**
 * Returns what removes the SDK token and every `authorization` value from a value that is about to
 * be written. It works on the serialised text, so the token is caught in a URL, a header, a body
 * or an error message alike. `add` names one more secret, learned while the run goes on, and `addContact`
 * the id of a contact, for which `live_check` writes the same stand-in.
 */
export function redactor(token) {
  const secrets = [];
  const add = (secret, placeholder) => {
    if (!secret || secrets.some(([spelling]) => spelling === secret)) return;
    const spellings = new Set([
      secret,
      JSON.stringify(secret).slice(1, -1),
      encodeURIComponent(secret),
      Buffer.from(secret).toString('base64'),
    ]);
    for (const spelling of spellings) secrets.push([spelling, placeholder]);
    secrets.sort((a, b) => b[0].length - a[0].length);
  };
  add(token, '<token>');
  let contacts = 0;
  const addContact = (id) => {
    if (typeof id !== 'string' || id.length < SHORTEST_LEARNED || secrets.some(([spelling]) => spelling === id)) return;
    contacts += 1;
    add(id, `<contact-${contacts}>`);
  };
  const text = (line) => secrets.reduce((out, [spelling, placeholder]) => out.replaceAll(spelling, placeholder), line);
  const value = (input) => {
    if (typeof input === 'string') return text(input);
    if (Array.isArray(input)) return input.map(value);
    if (input && typeof input === 'object') {
      return Object.fromEntries(
        Object.entries(input).map(([name, member]) => [
          text(name),
          name.toLowerCase() === 'authorization' && typeof member === 'string' ? '<redacted>' : value(member),
        ]),
      );
    }
    return input;
  };
  return { text, value, line: (input) => text(JSON.stringify(value(input))), add, addContact };
}

/** The value of every member `contact_id`, however deep it is. */
function contactIdsIn(body) {
  if (!body || typeof body !== 'object') return [];
  return Object.entries(body).flatMap(([name, member]) => (name === 'contact_id' ? [member] : contactIdsIn(member)));
}

/** A body as the recording holds it: parsed JSON, `{text}`, `{base64}` or `null`. */
export function recordedBody(bytes) {
  if (bytes === undefined || bytes === null) return null;
  const buffer = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes);
  if (buffer.length === 0) return null;
  let text;
  try {
    text = new TextDecoder('utf-8', { fatal: true }).decode(buffer);
  } catch {
    return { base64: buffer.toString('base64') };
  }
  try {
    return JSON.parse(text);
  } catch {
    return { text };
  }
}

/** Header names in lower case. A repeated name keeps every value, joined as HTTP joins them. */
export function recordedHeaders(headers) {
  const out = {};
  const entries = Array.isArray(headers)
    ? headers.map((header) => [header.name, header.value])
    : Object.entries(headers ?? {});
  for (const [name, value] of entries) {
    const key = name.toLowerCase();
    const joined = Array.isArray(value) ? value.join(', ') : String(value);
    out[key] = key in out ? `${out[key]}, ${joined}` : joined;
  }
  return out;
}

/** The decoded query of a URL. A repeated name keeps its last value. */
export function recordedQuery(url) {
  const out = {};
  for (const [name, value] of new URL(url).searchParams) out[name] = value;
  return out;
}

/**
 * Writes a recording. A line is written once its request and every request before it have an
 * answer, so the file is in start order while the run goes on and survives a crash of the runner.
 */
export class Recorder {
  #file;
  #redact;
  #recorder;
  #started = Date.now();
  #lines = [];
  #written = 0;

  /** `redact` is a redactor to share with the caller's other outputs. Without one, `token` makes one. */
  constructor({ file, recorder, token, redact, startedAt }) {
    this.#file = openSync(file, 'w');
    this.#redact = redact ?? redactor(token);
    this.#recorder = recorder;
    if (startedAt !== undefined) this.#started = startedAt;
  }

  /** Starts a line. `extra` holds members of the recorder's own, written after the shared ones. */
  begin({ method, url, headers, body }, extra = {}) {
    const line = {
      seq: this.#lines.length + 1,
      t_ms: Date.now() - this.#started,
      recorder: this.#recorder,
      method,
      url,
      path: new URL(url).pathname,
      query: recordedQuery(url),
      headers: recordedHeaders(headers),
      body: recordedBody(body),
      status: null,
      response_headers: {},
      response_body: null,
      ...extra,
    };
    const ids = [ABOUT_A_CONTACT.exec(line.path)?.[1], line.headers['x-ua-contact-id'], ...contactIdsIn(line.body)];
    ids.forEach(this.#redact.addContact);
    this.#lines.push({ line, done: false });
    return line.seq;
  }

  /** Completes a line. Without `status` the request got no answer. */
  finish(seq, { status = null, headers = {}, body = null, replaceBody, extra = {} } = {}) {
    const entry = this.#lines[seq - 1];
    if (!entry || entry.done) return;
    entry.line.status = status;
    entry.line.response_headers = recordedHeaders(headers);
    entry.line.response_body = replaceBody !== undefined ? replaceBody : recordedBody(body);
    Object.assign(entry.line, extra);
    const issued = entry.line.response_body?.token;
    if (typeof issued === 'string' && issued.length >= SHORTEST_LEARNED) this.#redact.add(issued, '<issued token>');
    contactIdsIn(entry.line.response_body).forEach(this.#redact.addContact);
    entry.done = true;
    this.#flush(false);
  }

  /** The lines so far, redacted, also the ones that have no answer yet. */
  lines() {
    return this.#lines.map((entry) => this.#redact.value(entry.line));
  }

  #flush(all) {
    while (this.#written < this.#lines.length && (all || this.#lines[this.#written].done)) {
      writeSync(this.#file, `${this.#redact.line(this.#lines[this.#written].line)}\n`);
      this.#written += 1;
    }
  }

  close() {
    this.#flush(true);
    closeSync(this.#file);
  }
}

/** Reads a recording. A line that is not JSON is an error that names the line. */
export function readRecording(file) {
  return readFileSync(file, 'utf8')
    .split('\n')
    .map((text, index) => ({ text: text.trim(), number: index + 1 }))
    .filter((line) => line.text)
    .map((line) => {
      try {
        return JSON.parse(line.text);
      } catch (error) {
        throw new Error(`${file}:${line.number}: not a JSON line (${error.message})`);
      }
    });
}
