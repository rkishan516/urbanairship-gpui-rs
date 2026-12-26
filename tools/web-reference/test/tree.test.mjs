// What `tree-<name>.json` says about a page. The page here is made of plain objects that answer
// what the walk asks of an element, so these tests need no browser. What a browser makes of a real
// scene is checked by running the harness.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pageLibrary } from '../lib/page.mjs';

/** The style of an element with these radii: one for all corners, or one for each from the top left on. */
function rounded(...radii) {
  const [topLeft, topRight = topLeft, bottomRight = topLeft, bottomLeft = topLeft] = radii;
  return {
    borderTopLeftRadius: topLeft,
    borderTopRightRadius: topRight,
    borderBottomRightRadius: bottomRight,
    borderBottomLeftRadius: bottomLeft,
  };
}

/** The radius of a node whose four corners are alike. */
function evenRadius({ radius }) {
  if (radius === null) return null;
  assert.deepEqual(radius, Array(4).fill(radius[0]));
  return radius[0];
}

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
  ...rounded('0px'),
  boxShadow: 'none',
  color: 'rgb(0, 0, 0)',
  fontFamily: '"Times New Roman"',
  fontSize: '16px',
  fontWeight: '400',
  textAlign: 'start',
  lineHeight: 'normal',
  objectFit: 'fill',
  outlineStyle: 'none',
  outlineWidth: '3px',
  outlineOffset: '0px',
  outlineColor: 'rgb(0, 0, 0)',
  fill: 'rgb(0, 0, 0)',
  stroke: 'none',
  strokeWidth: '1px',
};

/**
 * An element: its tag, where it is, and optionally its attributes, style, own text and children.
 * `inline` is a text with elements in it, in the order they are read. `bars` is the room its scroll
 * bars take from its width and its height, `words` the place of each word of its own text.
 */
function el(tag, box, { attrs = {}, style = {}, text = '', draws = false, inline = null, lines = [box], words = [], bars = [0, 0] } = {}, children = []) {
  const [x, y, width, height] = box;
  if (inline) children = inline.filter((part) => typeof part !== 'string');
  const node = {
    nodeType: 1,
    tagName: tag === 'svg' ? tag : tag.toUpperCase(),
    children,
    childNodes: inline
      ? inline.map((part) => (typeof part === 'string' ? { nodeType: 3, textContent: part } : part))
      : [...(text ? [{ nodeType: 3, textContent: text, words }] : []), ...children],
    shadowRoot: null,
    isContentEditable: false,
    options: [],
    computed: { ...STYLE, ...style },
    getAttribute: (name) => attrs[name] ?? null,
    hasAttribute: (name) => Object.hasOwn(attrs, name),
    getBoundingClientRect: () => ({ x, y, width, height }),
    getClientRects: () => lines.map(([left, top, w, h]) => ({ x: left, y: top, width: w, height: h })),
    getRootNode: () => ({ getElementById: () => null }),
    // Only asked whether a dot of an indicator holds a shape.
    querySelector: () => (draws ? {} : null),
    offsetWidth: width,
    clientLeft: 0,
    clientTop: 0,
    clientWidth: width - bars[0],
    clientHeight: height - bars[1],
    offsetHeight: height,
    querySelectorAll: () => children.flatMap((child) => [child, ...child.querySelectorAll()]),
  };
  Object.defineProperty(node, 'textContent', { get: () => text + children.map((child) => child.textContent).join(' ') });
  return node;
}

/** The tree the harness would write for a page whose body holds `roots`. */
function treeOf(roots, viewport = { w: 480, h: 640 }) {
  const head = {};
  const body = { children: roots };
  // A range knows the place of the word it starts at.
  const createRange = () => {
    let place = [];
    return {
      setStart: (part, at) => {
        const word = part.textContent.slice(0, at).split(/\s+/).length - 1;
        place = part.words?.[word] ? [part.words[word]] : [];
      },
      setEnd: () => {},
      getClientRects: () => place.map(([x, y, width, height]) => ({ x, y, width, height })),
    };
  };
  const page = { head, body, createRange, documentElement: { children: [head, body] }, defaultView: { getComputedStyle: (node) => node.computed } };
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

test('a control without a name has an empty text, which is not the null of a node that has no name to read', () => {
  const box = [0, 0, 48, 48];
  const named = { attrs: { 'aria-label': 'Close' } };
  const tree = treeOf([
    el('button', box),
    el('img', box),
    el('svg', box),
    el('input', box),
    el('input', box, named),
    el('select', box),
    el('select', box, named),
    el('div', box, { style: WHITE }),
  ]);
  assert.deepEqual(tree.nodes.map((node) => [node.kind, node.text]), [
    ['button', ''],
    ['image', ''],
    ['icon', ''],
    ['input', ''],
    ['input', ''],
    ['dropdown', ''],
    ['dropdown', ''],
    ['container', null],
  ]);
});

test('a field says what is in it and what it is called, each on its own', () => {
  const box = [0, 0, 200, 48];
  const field = (attrs, more = {}) => Object.assign(el('input', box, { attrs }), more);
  const hint = { placeholder: 'Harbor' };
  const labels = [{ textContent: ' Your harbor ' }];
  const said = (node) => {
    const [{ text, name }] = treeOf([node]).nodes;
    return [text, name];
  };
  assert.deepEqual(said(field({ ...hint, 'aria-label': 'Your harbor' })), ['Harbor', 'Your harbor']);
  assert.deepEqual(said(field({ ...hint, 'aria-label': 'Your harbor' }, { value: 'North' })), ['North', 'Your harbor']);
  assert.deepEqual(said(field({ ...hint, title: 'Where to' }, { labels })), ['Harbor', 'Your harbor']);
  assert.deepEqual(said(field({ ...hint, title: 'Where to' })), ['Harbor', 'Where to']);
  assert.deepEqual(said(field(hint, { value: 'North' })), ['North', 'Harbor'], 'a browser takes the placeholder for the name');
  assert.deepEqual(said(field({})), ['', '']);
  const chosen = [{ textContent: 'North pier' }];
  assert.deepEqual(said(Object.assign(el('select', box, { attrs: { 'aria-label': 'Pier' } }), { selectedOptions: chosen })), ['North pier', 'Pier']);
  assert.ok(!('name' in treeOf([el('button', box, { text: 'Go' })]).nodes[0]), 'the text of a button is its name');
});

test('the parts of a scene are named by the kinds of the contract, in the order they are drawn', () => {
  const tree = treeOf([
    el('div', [0, 0, 480, 0], { attrs: { class: '_ua-reset' } }, [
      el('div', [0, 0, 480, 640], { style: { backgroundColor: 'rgba(0, 0, 0, 0.5)' } }, [
        el('div', [24, 96, 432, 448], { attrs: { role: 'dialog' }, style: { ...WHITE, ...rounded('12px') } }, [
          el('div', [24, 96, 432, 400], {}, [
            el('div', [24, 96, 432, 400], { attrs: { 'data-scene-item-id': 'welcome', tabindex: '0' } }, [
              el('span', [48, 150, 384, 30], {
                text: 'Welcome aboard',
                style: { color: 'rgb(27, 36, 48)', fontFamily: 'sans-serif', fontSize: '24px', fontWeight: '700' },
              }),
              el('div', [48, 260, 384, 48], { attrs: { role: 'button', tabindex: '0' }, style: { backgroundColor: 'rgb(15, 118, 85)', ...rounded('8px') } }, [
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
      ['container', null],
      ['container', null],
    ],
  );
  const [shade, dialog, , label, button] = tree.nodes;
  assert.equal(shade.background, '#00000080');
  assert.deepEqual(
    { x: dialog.x, y: dialog.y, w: dialog.w, h: dialog.h, background: dialog.background, radius: evenRadius(dialog) },
    { x: 24, y: 96, w: 432, h: 448, background: '#ffffffff', radius: 12 },
  );
  assert.deepEqual(
    { color: label.color, family: label.font_family, size: label.font_size, weight: label.font_weight },
    { color: '#1b2430ff', family: 'sans-serif', size: 24, weight: 700 },
  );
  // A button is listed with the colour and the font of the text inside it.
  assert.deepEqual(
    { color: button.color, background: button.background, weight: button.font_weight, radius: evenRadius(button) },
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
  assert.deepEqual(nodes.map((node) => node.marked), [undefined, 'marked', undefined, undefined, undefined]);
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
    nodes.map((node) => [node.path, node.kind, node.x, node.y, node.w, node.h, node.background, node.marked]),
    [
      ['0', 'label', 0, 9, 300, 40, null, undefined],
      ['0/0', 'container', 200, 10, 100, 17, '#ffff00ff', 'marked words'],
      ['0/0:1', 'container', 0, 30, 60, 17, '#ffff00ff', 'marked words'],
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
    el('div', [24, 128, 432, 384], { attrs: { role: 'dialog' }, style: { ...rounded('12px'), overflowX: 'hidden', overflowY: 'hidden' } }, [
      el('div', [24, 128, 432, 384], { style: WHITE }, [
        el('div', [40, 264, 400, 43], { style: { backgroundColor: 'rgb(99, 175, 241)', ...rounded('4px') } }),
        el('div', [24, 128, 432, 100], { style: { backgroundColor: 'rgb(238, 238, 238)' } }),
      ]),
    ]),
  ]);

  assert.deepEqual(
    tree.nodes.map((node) => [node.background, evenRadius(node)]),
    [
      ['#ffffffff', 12],
      ['#63aff1ff', 4],
      ['#eeeeeeff', 0],
    ],
  );
});

test('every corner has its own radius, from the top left on in the order of the clock', () => {
  const corners = rounded('12px', '8px', '0px', '4px');
  const [box] = treeOf([el('div', [0, 0, 200, 100], { style: { ...WHITE, ...corners } })]).nodes;
  assert.deepEqual(box.radius, [12, 8, 0, 4]);

  const cut = { ...rounded('0px', '0px', '16px', '0px'), overflowX: 'hidden', overflowY: 'hidden' };
  const inner = el('div', [0, 0, 200, 100], { style: { ...WHITE, ...corners } });
  const [filled] = treeOf([el('div', [0, 0, 200, 100], { style: cut }, [inner])]).nodes;
  assert.deepEqual(filled.radius, [12, 8, 16, 4], 'one of the two cuts each corner');
});

test('radii that do not fit beside each other shrink together, as CSS says', () => {
  const drawn = (width, height, ...radii) =>
    treeOf([el('div', [0, 0, width, height], { style: { ...WHITE, ...rounded(...radii) } })]).nodes[0].radius;
  assert.deepEqual(drawn(168, 40, '100px'), [20, 20, 20, 20]);
  assert.deepEqual(drawn(168, 40, '8px'), [8, 8, 8, 8]);
  assert.deepEqual(drawn(370, 46, '40px', '40px', '0px', '0px'), [40, 40, 0, 0], 'nothing beside them on the short sides');
  assert.deepEqual(drawn(370, 46, '60px', '60px', '0px', '0px'), [46, 46, 0, 0]);
  assert.deepEqual(drawn(100, 100, '90px', '60px', '10px', '0px'), [60, 40, 6.67, 0], 'the fullest side sets the scale for all');
});

test('a corner that is wider than high is written with both radii', () => {
  const drawn = (width, height, ...radii) =>
    treeOf([el('div', [0, 0, width, height], { style: { ...WHITE, ...rounded(...radii) } })]).nodes[0].radius;
  assert.deepEqual(drawn(200, 80, '10%'), Array(4).fill([20, 8]));
  assert.deepEqual(drawn(200, 80, '12px 6px', '0px'), [[12, 6], 0, [12, 6], [12, 6]]);
  assert.deepEqual(drawn(80, 80, '50%'), [40, 40, 40, 40]);
});

test('a button that shows no words has a name to read out and no colour of a text', () => {
  const button = (children, text) =>
    treeOf([el('button', [0, 0, 48, 48], { attrs: { role: 'button', 'aria-label': 'Close' }, text }, children)]).nodes[0];
  const cross = el('svg', [14, 14, 20, 20]);
  assert.deepEqual([button([cross]).text, button([cross]).color], ['Close', null]);
  assert.deepEqual([button([], 'x').text, button([], 'x').color], ['Close', '#000000ff']);
});

test('a text that an ancestor cuts says which part of it shows', () => {
  const tree = treeOf([
    el('div', [24, 96, 432, 200], { style: { ...WHITE, overflowX: 'hidden', overflowY: 'hidden' } }, [
      el('span', [48, 120, 200, 20], { text: 'Whole' }),
      el('span', [48, 280, 200, 40], { text: 'Cut' }),
    ]),
  ]);

  assert.deepEqual(
    tree.nodes.map((node) => [node.text, node.h, node.shown]),
    [
      [null, 200, undefined],
      ['Whole', 20, undefined],
      ['Cut', 40, { x: 48, y: 280, w: 200, h: 16 }],
    ],
  );
});

test('rounded corners of an ancestor that lets its content overflow are not those of the box inside', () => {
  const tree = treeOf([
    el('div', [24, 128, 432, 384], { style: { ...rounded('12px') } }, [el('div', [24, 128, 432, 384], { style: WHITE })]),
  ]);

  assert.deepEqual(tree.nodes.map((node) => evenRadius(node)), [0]);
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

test('a link over two lines ends with its last letter, not with the blank the line ends with', () => {
  const link = el('a', [44, 151, 354.3, 36], {
    text: 'the long rules',
    attrs: { href: '#' },
    style: { display: 'inline' },
    words: [[253, 151, 60, 17], [320, 151, 73.84, 17], [44, 170, 40, 17]],
  });
  const { nodes } = treeOf([el('span', [44, 150, 392, 38], { inline: ['As ', link, ' say.'] })]);
  const found = nodes.find((node) => node.kind === 'button');
  assert.deepEqual([found.x, found.w], [44, 349.84]);
});

test('a box that is drawn around a control and again on it is listed once, with the control', () => {
  const at = [170, 364, 140, 44];
  const box = (backgroundColor) => ({ backgroundColor, ...rounded('8px') });
  const button = (style, text) => el('div', at, { attrs: { role: 'button' }, style, text });
  const page = (outer, inner) => treeOf([el('div', at, { style: outer }, [button(inner, 'Go on')])]).nodes
    .map((node) => [node.kind, node.background, evenRadius(node)]);
  const [green, red, veil, none] = ['rgb(0, 128, 0)', 'rgb(255, 0, 0)', 'rgba(255, 0, 0, 0.5)', STYLE.backgroundColor];

  assert.deepEqual(page(box(green), box(green)), [['button', '#008000ff', 8]]);
  assert.deepEqual(page(box(green), { backgroundColor: none }), [['button', '#008000ff', 8]], 'the fill is what shows');
  assert.deepEqual(page(box(green), box(red)), [['button', '#ff0000ff', 8]], 'the lower box cannot be seen');
  assert.deepEqual(page(box(green), box(veil)), [['container', '#008000ff', 8], ['button', '#ff000080', 8]], 'both show');
  assert.deepEqual(
    page(box(green), { backgroundColor: red }),
    [['container', '#008000ff', 8], ['button', '#ff0000ff', 0]],
    'the corners are not the same',
  );
});

test('a box that is larger than the control in it stays a box', () => {
  const { nodes } = treeOf([
    el('div', [160, 354, 160, 64], { style: WHITE }, [el('div', [170, 364, 140, 44], { attrs: { role: 'button' }, style: WHITE, text: 'Go on' })]),
  ]);
  assert.deepEqual(nodes.map((node) => node.kind), ['container', 'button']);
});

test('a checkbox has the fill of the shape that covers it, and not that of its mark', () => {
  const shape = (tag, box, style) => el(tag, box, { style });
  const box = (...shapes) => el('svg', [44, 270, 24, 24], { attrs: { role: 'checkbox', 'aria-checked': 'true' } }, shapes);
  const outline = { fill: 'rgb(16, 16, 16)', stroke: 'rgb(0, 0, 0)', strokeWidth: '2px' };
  const { nodes } = treeOf([
    box(shape('path', [45, 271, 22, 22], outline), shape('path', [50, 276, 12, 12], { fill: 'rgb(255, 255, 255)' })),
    box(shape('ellipse', [44, 270, 24, 24], { fill: 'rgb(255, 0, 0)' })),
    box(shape('path', [44, 270, 24, 24], { fill: 'none' })),
  ]);
  assert.deepEqual(
    nodes.map((node) => [node.kind, node.background, evenRadius(node)]),
    [
      ['checkbox', '#101010ff', null],
      ['checkbox', '#ff0000ff', 12],
      ['checkbox', null, 0],
    ],
  );
});

test('a radio button made of a layout looks like the box in its place and holds what is in it', () => {
  const card = { backgroundColor: 'rgb(238, 242, 246)', ...rounded('8px') };
  const dot = el('div', [407, 242, 12, 12], { style: { backgroundColor: 'rgb(34, 170, 102)', ...rounded('6px') } });
  const mark = el('svg', [380, 240, 20, 20], {}, [el('path', [382, 242, 16, 16], { style: { fill: 'rgb(74, 100, 128)' } })]);
  const { nodes } = treeOf([
    el('button', [48, 193, 384, 74], { attrs: { role: 'radio', 'aria-checked': 'false' } }, [
      el('div', [48, 193, 384, 74], { style: card }, [el('span', [61, 204, 39, 18], { text: 'Pier 1' }), dot, mark]),
    ]),
  ]);
  assert.deepEqual(
    nodes.map((node) => [node.path, node.kind, node.text, node.background, node.radius?.[0], node.color]),
    [
      ['0', 'radio', 'Pier 1', '#eef2f6ff', 8, null],
      ['0/0/0', 'label', 'Pier 1', null, 0, '#000000ff'],
      ['0/0/1', 'container', null, '#22aa66ff', 6, null],
      ['0/0/2', 'icon', '', null, 0, '#4a6480ff'],
    ],
  );
  assert.equal(nodes[0].checked, 'false');
});

test('a box in a layout control that has its own fill is a node', () => {
  const at = [48, 193, 384, 74];
  const { nodes } = treeOf([
    el('div', at, { attrs: { role: 'checkbox' }, style: { backgroundColor: 'rgb(1, 2, 3)' } }, [
      el('div', at, { style: { backgroundColor: 'rgba(238, 242, 246, 0.5)' } }, [el('div', at, { style: WHITE })]),
    ]),
  ]);
  assert.deepEqual(nodes.map((node) => [node.kind, node.background]), [
    ['checkbox', '#010203ff'],
    ['container', '#eef2f680'],
    ['container', '#ffffffff'],
  ]);
});

test('an icon has the colour that all its shapes are painted in', () => {
  const shape = (style) => el('path', [10, 10, 20, 20], { style });
  const icon = (...shapes) => el('svg', [10, 10, 20, 20], {}, shapes);
  const { nodes } = treeOf([
    icon(shape({ fill: 'none' }), shape({ fill: 'rgb(74, 100, 128)' })),
    icon(shape({ fill: 'none', stroke: 'rgb(1, 2, 3)' })),
    icon(shape({ fill: 'rgb(74, 100, 128)' }), shape({ fill: 'rgb(255, 0, 0)' })),
    icon(),
  ]);
  assert.deepEqual(nodes.map((node) => node.color), ['#4a6480ff', '#010203ff', null, null]);
});

test('each dot of a page indicator is a box with its colour', () => {
  const dot = (x, fill) => el('svg', [x, 629, 7, 7], { draws: true }, [el('svg', [x, 629, 7, 7], {}, [el('ellipse', [x, 629, 7, 7], { style: { fill } })])]);
  const { nodes } = treeOf([el('div', [224, 629, 32, 7], {}, [dot(230, 'rgb(123, 124, 132)'), dot(243, 'rgb(188, 189, 194)')])]);
  assert.deepEqual(
    nodes.map((node) => [node.path, node.kind, node.x, node.y, node.w, node.h, node.background, evenRadius(node)]),
    [
      ['0', 'indicator', 224, 629, 32, 7, null, 0],
      ['0/0', 'container', 230, 629, 7, 7, '#7b7c84ff', 3.5],
      ['0/1', 'container', 243, 629, 7, 7, '#bcbdc2ff', 3.5],
    ],
  );
});

test('the tree lists the outlines on show, also around an element that is no node', () => {
  const line = { outlineStyle: 'solid', outlineWidth: '2px', outlineOffset: '-2px', outlineColor: 'rgb(0, 120, 215)' };
  const { nodes, rings } = treeOf([
    el('div', [40, 100, 400, 300], { style: line }, [
      el('button', [60, 120, 100, 40], { text: 'Go on', style: { outlineStyle: 'auto', outlineWidth: '1px', outlineColor: 'rgb(16, 16, 16)' } }),
      el('button', [60, 180, 100, 40], { text: 'Not now', style: { ...line, outlineWidth: '0px' } }),
      el('button', [60, 240, 100, 40], { text: 'Never', style: { ...line, visibility: 'hidden' } }),
    ]),
  ]);
  assert.deepEqual(rings, [
    { path: '0', x: 40, y: 100, w: 400, h: 300, style: 'solid', width: 2, offset: -2, color: '#0078d7ff' },
    { path: '0/0', x: 60, y: 120, w: 100, h: 40, style: 'auto', width: 1, offset: 0, color: '#101010ff' },
  ]);
  assert.equal(nodes.length, 3);
});

test('the frame that runs right around a text field belongs to the field', () => {
  const frame = { backgroundColor: 'rgb(249, 249, 249)', ...rounded('8px'), borderTopWidth: '1px', borderTopStyle: 'solid' };
  const page = (inset) => treeOf([
    el('div', [40, 140, 400, 120], { style: frame }, [
      el('textarea', [40 + inset, 140 + inset, 400 - 2 * inset, 120 - 2 * inset]),
    ]),
  ]).nodes.map((node) => [node.kind, node.x, node.background, evenRadius(node), node.border?.width]);

  assert.deepEqual(page(1), [['input', 41, '#f9f9f9ff', 8, 1]]);
  assert.deepEqual(page(6).map(([kind]) => kind), ['container', 'input'], 'room between the frame and the field');
});

test('a scroll bar that takes room is listed where it is', () => {
  const area = (overflow, bars) => el('div', [16, 27, 448, 573], { style: overflow, bars });
  const { nodes } = treeOf([
    area({ overflowX: 'auto', overflowY: 'auto' }, [15, 0]),
    area({ overflowX: 'auto', overflowY: 'auto' }, [0, 15]),
    area({ overflowX: 'auto', overflowY: 'auto' }, [0, 0]),
  ]);
  assert.deepEqual(
    nodes.map((node) => [node.kind, node.x, node.y, node.w, node.h, node.background]),
    [
      ['scrollbar', 449, 27, 15, 573, null],
      ['scrollbar', 16, 585, 448, 15, null],
    ],
  );
});
