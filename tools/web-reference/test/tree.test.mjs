// What `tree-<name>.json` says about a page. The page here is made of plain objects that answer
// what the walk asks of an element, so these tests need no browser. What a browser makes of a real
// scene is checked by running the harness.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pageLibrary } from '../lib/page.mjs';

const STYLE = {
  display: 'block',
  visibility: 'visible',
  opacity: '1',
  position: 'static',
  overflowX: 'visible',
  overflowY: 'visible',
  backgroundColor: 'rgba(0, 0, 0, 0)',
  backgroundImage: 'none',
  borderTopStyle: 'none',
  borderTopWidth: '0px',
  borderTopColor: 'rgb(0, 0, 0)',
  borderLeftStyle: 'none',
  borderLeftWidth: '0px',
  borderTopLeftRadius: '0px',
  boxShadow: 'none',
  color: 'rgb(0, 0, 0)',
  fontFamily: '"Times New Roman"',
  fontSize: '16px',
  fontWeight: '400',
  textAlign: 'start',
  lineHeight: 'normal',
  objectFit: 'fill',
};

/**
 * An element: its tag, where it is, and optionally its attributes, style, own text and children.
 * `inline` is a text with elements in it, in the order they are read.
 */
function el(tag, box, { attrs = {}, style = {}, text = '', draws = false, inline = null, lines = [box] } = {}, children = []) {
  const [x, y, width, height] = box;
  if (inline) children = inline.filter((part) => typeof part !== 'string');
  const node = {
    nodeType: 1,
    tagName: tag === 'svg' ? tag : tag.toUpperCase(),
    children,
    childNodes: inline
      ? inline.map((part) => (typeof part === 'string' ? { nodeType: 3, textContent: part } : part))
      : [...(text ? [{ nodeType: 3, textContent: text }] : []), ...children],
    shadowRoot: null,
    isContentEditable: false,
    computed: { ...STYLE, ...style },
    getAttribute: (name) => attrs[name] ?? null,
    hasAttribute: (name) => Object.hasOwn(attrs, name),
    getBoundingClientRect: () => ({ x, y, width, height }),
    getClientRects: () => lines.map(([left, top, w, h]) => ({ x: left, y: top, width: w, height: h })),
    getRootNode: () => ({ getElementById: () => null }),
    // Only asked whether a dot of an indicator holds a shape.
    querySelector: () => (draws ? {} : null),
    querySelectorAll: () => children.flatMap((child) => [child, ...child.querySelectorAll()]),
  };
  Object.defineProperty(node, 'textContent', { get: () => text + children.map((child) => child.textContent).join(' ') });
  return node;
}

/** The tree the harness would write for a page whose body holds `roots`. */
function treeOf(roots, viewport = { w: 480, h: 640 }) {
  const head = {};
  const body = { children: roots };
  const page = { head, body, documentElement: { children: [head, body] }, defaultView: { getComputedStyle: (node) => node.computed } };
  const adopt = (node) => {
    node.ownerDocument = page;
    node.children.forEach(adopt);
  };
  roots.forEach(adopt);
  Object.assign(globalThis, { document: page, innerWidth: viewport.w, innerHeight: viewport.h });
  try {
    return pageLibrary().tree();
  } finally {
    delete globalThis.document;
    delete globalThis.innerWidth;
    delete globalThis.innerHeight;
  }
}

const WHITE = { backgroundColor: 'rgb(255, 255, 255)' };

test('the tree holds what the SDK draws into the place of the page, and not the place itself', () => {
  const scene = el('div', [0, 0, 240, 60], { style: WHITE }, [el('span', [16, 16, 200, 20], { text: 'Welcome aboard' })]);
  const place = el('div', [0, 0, 480, 200], { attrs: { 'data-harness': 'place' }, style: { backgroundColor: 'rgb(1, 2, 3)' } }, [scene]);
  const tree = treeOf([el('script', [0, 0, 0, 0], { attrs: { 'data-harness': '' } }), place]);
  assert.deepEqual(tree.nodes.map((node) => [node.kind, node.text, node.x, node.y, node.w, node.h]), [
    ['container', null, 0, 0, 240, 60],
    ['label', 'Welcome aboard', 16, 16, 200, 20],
  ]);
});

test('the parts of a scene are named by the kinds of the contract, in the order they are drawn', () => {
  const tree = treeOf([
    el('div', [0, 0, 480, 0], { attrs: { class: '_ua-reset' } }, [
      el('div', [0, 0, 480, 640], { style: { backgroundColor: 'rgba(0, 0, 0, 0.5)' } }, [
        el('div', [24, 96, 432, 448], { attrs: { role: 'dialog' }, style: { ...WHITE, borderTopLeftRadius: '12px' } }, [
          el('div', [24, 96, 432, 400], {}, [
            el('div', [24, 96, 432, 400], { attrs: { 'data-scene-item-id': 'welcome', tabindex: '0' } }, [
              el('span', [48, 150, 384, 30], {
                text: 'Welcome aboard',
                style: { color: 'rgb(27, 36, 48)', fontFamily: 'sans-serif', fontSize: '24px', fontWeight: '700' },
              }),
              el('div', [48, 260, 384, 48], { attrs: { role: 'button', tabindex: '0' }, style: { backgroundColor: 'rgb(15, 118, 85)', borderTopLeftRadius: '8px' } }, [
                el('span', [200, 274, 80, 20], { text: 'Continue', style: { color: 'rgb(255, 255, 255)', fontWeight: '700' } }),
              ]),
            ]),
          ]),
          el('div', [224, 516, 32, 12], { attrs: { 'aria-hidden': 'true' } }, [
            el('svg', [224, 516, 12, 12], { draws: true }),
            el('svg', [244, 516, 12, 12], { draws: true }),
          ]),
        ]),
      ]),
    ]),
  ]);

  assert.deepEqual(tree.viewport, { w: 480, h: 640 });
  assert.deepEqual(
    tree.nodes.map((node) => [node.kind, node.text]),
    [
      ['shade', null],
      ['container', null],
      ['pager', null],
      ['label', 'Welcome aboard'],
      ['button', 'Continue'],
      ['indicator', null],
    ],
  );
  const [shade, dialog, , label, button] = tree.nodes;
  assert.equal(shade.background, '#00000080');
  assert.deepEqual(
    { x: dialog.x, y: dialog.y, w: dialog.w, h: dialog.h, background: dialog.background, radius: dialog.radius },
    { x: 24, y: 96, w: 432, h: 448, background: '#ffffffff', radius: 12 },
  );
  assert.deepEqual(
    { color: label.color, family: label.font_family, size: label.font_size, weight: label.font_weight },
    { color: '#1b2430ff', family: 'sans-serif', size: 24, weight: 700 },
  );
  // A button is listed with the colour and the font of the text inside it.
  assert.deepEqual(
    { color: button.color, background: button.background, weight: button.font_weight, radius: button.radius },
    { color: '#ffffffff', background: '#0f7655ff', weight: 700, radius: 8 },
  );
});

test('a label is listed with every word in it, its links as buttons and its marks as boxes', () => {
  const at = [0, 0, 100, 20];
  const page = [
    el('span', [0, 0, 300, 60], {
      style: { color: 'rgb(32, 32, 32)' },
      inline: [
        'Read ',
        el('strong', at, { inline: [el('em', at, { text: 'all' })] }),
        ', the ',
        el('mark', [60, 0, 50, 20], { text: 'marked', style: { backgroundColor: 'rgb(255, 255, 0)' } }),
        ' and ',
        el('strong', at, { inline: [el('a', at, { text: 'the rules', attrs: { href: '#' }, style: { color: 'rgb(0, 0, 255)' } })] }),
        '.',
        el('br', [0, 0, 0, 20]),
        'Thank you',
      ],
    }),
    el('span', at, { inline: [el('a', at, { text: 'Only a link', attrs: { href: '#' } })] }),
  ];
  const { nodes } = treeOf(page);
  assert.deepEqual(
    nodes.map((node) => [node.path, node.kind, node.text, node.color, node.background]),
    [
      ['0', 'label', 'Read all, the marked and the rules. Thank you', '#202020ff', null],
      ['0/1', 'container', null, null, '#ffff00ff'],
      ['0/2/0', 'button', 'the rules', '#0000ffff', null],
      ['1', 'label', 'Only a link', '#000000ff', null],
      ['1/0', 'button', 'Only a link', '#000000ff', null],
    ],
  );
});

test('a link in a label is as high as its lines, and other boxes are as high as the browser says', () => {
  const link = (display) => el('a', [40, 11, 50, 17], { text: 'rules', attrs: { href: '#' }, style: { display, lineHeight: '20px', fontSize: '16px' } });
  const { nodes } = treeOf([
    el('span', [0, 10, 300, 40], { inline: ['Our ', link('inline')] }),
    el('span', [0, 10, 300, 40], { inline: ['Our ', link('inline-block')] }),
    el('div', [0, 10, 300, 40], {}, [link('inline')]),
  ]);
  const links = nodes.filter((node) => node.kind === 'button');
  assert.deepEqual(
    links.map((node) => [node.x, node.y, node.w, node.h]),
    [
      [40, 9.5, 50, 20],
      [40, 11, 50, 17],
      [40, 11, 50, 17],
    ],
  );
});

test('a mark over two lines is a box on each of them', () => {
  const mark = el('mark', [0, 10, 300, 37], {
    text: 'marked words',
    style: { backgroundColor: 'rgb(255, 255, 0)' },
    lines: [
      [200, 10, 100, 17],
      [0, 30, 60, 17],
    ],
  });
  const { nodes } = treeOf([el('span', [0, 9, 300, 40], { inline: ['Our ', mark, ' and more'] })]);
  assert.deepEqual(
    nodes.map((node) => [node.path, node.kind, node.x, node.y, node.w, node.h, node.background]),
    [
      ['0', 'label', 0, 9, 300, 40, null],
      ['0/0', 'container', 200, 10, 100, 17, '#ffff00ff'],
      ['0/0:1', 'container', 0, 30, 60, 17, '#ffff00ff'],
    ],
  );
});

test('a box around a link or around labels is no label', () => {
  const at = [0, 0, 100, 20];
  const { nodes } = treeOf([
    el('div', at, {}, [el('a', at, { text: 'Open', attrs: { href: '#' } })]),
    el('div', at, {}, [el('span', at, { text: 'One' }), el('span', at, { text: 'Two' })]),
  ]);
  assert.deepEqual(
    nodes.map((node) => [node.kind, node.text]),
    [
      ['button', 'Open'],
      ['label', 'One'],
      ['label', 'Two'],
    ],
  );
});

test('a box that fills an ancestor which cuts it to rounded corners is listed with those corners', () => {
  const tree = treeOf([
    el('div', [24, 128, 432, 384], { attrs: { role: 'dialog' }, style: { borderTopLeftRadius: '12px', overflowX: 'hidden', overflowY: 'hidden' } }, [
      el('div', [24, 128, 432, 384], { style: WHITE }, [
        el('div', [40, 264, 400, 43], { style: { backgroundColor: 'rgb(99, 175, 241)', borderTopLeftRadius: '4px' } }),
        el('div', [24, 128, 432, 100], { style: { backgroundColor: 'rgb(238, 238, 238)' } }),
      ]),
    ]),
  ]);

  assert.deepEqual(
    tree.nodes.map((node) => [node.background, node.radius]),
    [
      ['#ffffffff', 12],
      ['#63aff1ff', 4],
      ['#eeeeeeff', 0],
    ],
  );
});

test('rounded corners of an ancestor that lets its content overflow are not those of the box inside', () => {
  const tree = treeOf([
    el('div', [24, 128, 432, 384], { style: { borderTopLeftRadius: '12px' } }, [el('div', [24, 128, 432, 384], { style: WHITE })]),
  ]);

  assert.deepEqual(tree.nodes.map((node) => node.radius), [0]);
});

test('what an ancestor clips away, hides or keeps from being drawn is told apart from what shows', () => {
  const tree = treeOf([
    el('div', [24, 96, 432, 400], { style: { ...WHITE, overflowX: 'hidden', overflowY: 'hidden' } }, [
      el('span', [48, 120, 200, 20], { text: 'On the first page' }),
      el('span', [480, 120, 200, 20], { text: 'On the second page' }),
      el('div', [48, 200, 200, 20], { style: { visibility: 'hidden' } }, [el('span', [48, 200, 200, 20], { text: 'Hidden' })]),
      el('div', [48, 240, 200, 20], { style: { display: 'none' } }, [el('span', [48, 240, 200, 20], { text: 'Not drawn' })]),
    ]),
    el('div', [0, 0, 480, 640], { attrs: { 'data-harness': '' }, style: WHITE }),
  ]);

  assert.deepEqual(
    tree.nodes.map((node) => [node.kind, node.text, node.visible]),
    [
      ['container', null, true],
      ['label', 'On the first page', true],
      ['label', 'On the second page', false],
      ['label', 'Hidden', false],
    ],
  );
});
