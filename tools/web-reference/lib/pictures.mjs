// Pictures from disk that stand for the addresses in a scene.

import { readFileSync } from 'node:fs';

const TYPES = [
  ['image/png', (bytes) => bytes.subarray(0, 8).equals(Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'))],
  ['image/jpeg', (bytes) => bytes.subarray(0, 3).equals(Buffer.from([0xff, 0xd8, 0xff]))],
  ['image/gif', (bytes) => /^GIF8[79]a/.test(bytes.toString('latin1', 0, 6))],
  ['image/webp', (bytes) => bytes.toString('latin1', 0, 4) === 'RIFF' && bytes.toString('latin1', 8, 12) === 'WEBP'],
];

/** Splits `URL=FILE` at the last `=`, because an address may hold one. `null` when it is something else. */
export function pictureOf(text) {
  const at = text.lastIndexOf('=');
  const file = text.slice(at + 1);
  if (at < 0 || !file || !URL.canParse(text.slice(0, at))) return null;
  const url = new URL(text.slice(0, at));
  if (!['http:', 'https:'].includes(url.protocol)) return null;
  // A browser keeps the fragment of an address to itself.
  url.hash = '';
  return { url: url.href, file };
}

/** The answer for each address. Throws for a file that a browser would show as a broken picture. */
export function readPictures(pictures) {
  return new Map(
    pictures.map(({ url, file }) => {
      const body = readFileSync(file);
      const type = TYPES.find(([, matches]) => matches(body))?.[0];
      if (!type) throw new Error(`${file} is no PNG, JPEG, GIF or WebP picture`);
      return [url, { file, type, body }];
    }),
  );
}
