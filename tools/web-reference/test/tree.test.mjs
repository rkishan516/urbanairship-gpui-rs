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

/** An element: its tag, where it is, and optionally its attributes, style, own text and children. */
function el(tag, box, { attrs = {}, style = {}, text = '', draws = false } = {}, children = []) {
  const [x, y, width, height] = box;
  const node = {
    nodeType: 1,
    tagName: tag === 'svg' ? tag : tag.toUpperCase(),
    children,
    childNodes: [...(text ? [{ nodeType: 3, textContent: text }] : []), ...children],
    shadowRoot: null,
    isContentEditable: false,
    computed: { ...STYLE, ...style },
    getAttribute: (name) => attrs[name] ?? null,
    hasAttribute: (name) => Object.hasOwn(attrs, name),
    getBoundingClientRect: () => ({ x, y, width, height }),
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
