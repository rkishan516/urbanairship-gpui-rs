// The harness page, and the functions that run inside it.

import { readFileSync } from 'node:fs';

const COLOR = /^[#A-Za-z0-9(),.%\s-]+$/;

/** The text of a stylesheet file. A byte order mark would be read as a part of the first selector. */
export const readStylesheet = (file) => new TextDecoder().decode(readFileSync(file));

/**
 * Reports each address that the scene asks the host to open, and opens none of them. A button calls
 * `window.open`. A link in a text is an element that the browser itself follows, unless a listener
 * cancels the click.
 */
function reportOpened() {
  const report = (url, target) => window.__webrefReport(JSON.stringify({ opened: { url, target } }));
  window.open = (url = '', target = null) => {
    report(url, target);
    return null;
  };
  window.addEventListener('click', (event) => {
    const link = event.composedPath().find((node) => node.tagName === 'A' && node.hasAttribute('href'));
    if (!link || event.defaultPrevented) return;
    event.preventDefault();
    report(link.getAttribute('href'), link.getAttribute('target'));
  });
}

/**
 * The page that loads the SDK. The loader does what Airship's documented snippet does: it puts a
 * promise with an `_async_setup` method under `window.UA`, then adds an async script element to
 * the head. The SDK script calls `_async_setup` with a function that takes the options and gives
 * back the SDK, and the promise resolves to it. With `embedded` the page has a place for the
 * messages of that embedded id, and the promise resolves once the SDK has taken it.
 */
export function harnessPage({ scriptUrl, options, background, font, hostCss, htmlAttributes, embedded }) {
  if (!COLOR.test(background)) throw new Error(`"${background}" is not a colour this page accepts`);
  const json = (value) => JSON.stringify(value).replaceAll('<', '\\u003c');
  const attributes = Object.entries({ lang: 'en', ...htmlAttributes })
    .map(([name, value]) => ` ${name}="${value.replaceAll('&', '&amp;').replaceAll('"', '&quot;')}"`);
  // Such an escape can end neither the string nor the style element.
  const family = font?.family.replace(/["\\<\p{Cc}]/gu, (it) => `\\${it.codePointAt(0).toString(16)} `);
  const bodyFont = font ? ` body { font: ${font.size}px "${family}"; }` : '';
  const place = embedded ? `<div data-harness="place" style="width: ${embedded.width}px; height: ${embedded.height}px"></div>\n` : '';
  const placed = embedded
    ? `Promise.resolve(setup(options)).then(async function (sdk) {
      await sdk.components.embeddedViews.create(document.querySelector('[data-harness=place]'), ${json(embedded.id)});
      return sdk;
    })`
    : 'setup(options)';
  return `<!doctype html>
<html${attributes.join('')}>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Web SDK reference</title>
<style>html, body { margin: 0; height: 100%; background: ${background}; }${bodyFont}</style>
<style>${hostCss.replace(/<\/(?=style)/gi, '<\\/')}</style>
</head>
<body>
${place}<script data-harness>
window.__webref = { ready: true, loader: 'the script has not arrived' };
(${reportOpened})();
(function (name, src, options) {
  var settle;
  var ready = new Promise(function (resolve, reject) {
    settle = function (error, sdk) { error ? reject(error) : resolve(sdk); };
  });
  ready._async_setup = function (setup) {
    window.__webref.loader = 'the script asked for the options';
    try { settle(null, ${placed}); } catch (error) { settle(error); }
  };
  window[name] = ready;
  var script = document.createElement('script');
  script.src = src;
  script.async = true;
  script.id = '_uasdk';
  script.rel = name;
  script.onload = function () {
    if (window.__webref.loader === 'the script has not arrived') window.__webref.loader = 'the script ran and did not ask for the options';
  };
  script.onerror = function () { settle(new Error('the SDK script did not load from ' + src)); };
  document.head.appendChild(script);
})('UA', ${json(scriptUrl)}, ${json(options)});
</script>
</body>
</html>
`;
}

// The functions of `SDK_OPS` run inside the page, so they can use nothing but their two arguments
// and the page's globals. That goes for the ones that two ops share too.

const editTags = async (sdk, step) => {
  const editor = await (step.op.startsWith('contact.') ? sdk.contact : sdk.channel).editTags();
  for (const [group, edit] of Object.entries(step.groups ?? { [step.group]: step })) {
    if (edit.set) editor.set(group, edit.set);
    if (edit.add) editor.add(group, edit.add);
    if (edit.remove) editor.remove(group, edit.remove);
  }
  return editor.apply();
};

const editAttributes = async (sdk, step) => {
  const editor = await (step.op.startsWith('contact.') ? sdk.contact : sdk.channel).editAttributes();
  for (const [name, value] of Object.entries(step.set ?? {})) editor.set(name, value);
  for (const name of step.remove ?? []) editor.remove(name);
  return editor.apply();
};

/** The calls of the Web SDK behind each op. */
export const SDK_OPS = {
  'privacy.enable': (sdk, step) => sdk.privacyManager.enable(...step.features),
  'privacy.disable': (sdk, step) => sdk.privacyManager.disable(...step.features),
  data_collection: (sdk, step) => sdk.setDataCollectionEnabled(step.enabled),
  create: (sdk) => sdk.create(),
  'contact.reset': (sdk) => sdk.contact.reset(),
  'contact.identify': (sdk, step) => sdk.contact.identify(step.id),
  'contact.tags': editTags,
  'contact.attributes': editAttributes,
  'contact.subscriptions': (sdk, step) => {
    const editor = sdk.contact.subscriptions.edit();
    for (const list of step.subscribe ?? []) editor.subscribe(list, step.scope);
    for (const list of step.unsubscribe ?? []) editor.unsubscribe(list, step.scope);
    return editor.apply();
  },
  'locale.set': (sdk, step) => sdk.locale.set({ language: step.language, country: step.country }),
  'channel.tags': editTags,
  'channel.attributes': editAttributes,
  'channel.subscriptions': (sdk, step) => {
    const editor = sdk.channel.subscriptions.edit();
    for (const list of step.subscribe ?? []) editor.subscribe(list);
    for (const list of step.unsubscribe ?? []) editor.unsubscribe(list);
    return editor.apply();
  },
  'channel.id': (sdk) => sdk.channel.id(),
  'iaa.paused': (sdk, step) => sdk.components.inAppAutomation.setPaused(step.value),
  'iaa.display_delegate': (sdk, step) => {
    const plain = (value) => {
      try {
        return JSON.parse(JSON.stringify(value));
      } catch (error) {
        return { unreadable: String(error) };
      }
    };
    const report = (callback, args, answer) =>
      window.__webrefReport(JSON.stringify({ callback, args: plain(args), answer }));
    window.__webref.ready = step.ready;
    return sdk.components.inAppAutomation.setDisplayDelegate({
      isMessageReadyToDisplay: (...args) => {
        const answer = window.__webref.ready;
        report('isMessageReadyToDisplay', args, answer);
        return answer;
      },
      messageWillDisplay: (...args) => report('messageWillDisplay', args, null),
      messageFinishedDisplaying: (...args) => report('messageFinishedDisplaying', args, null),
    });
  },
  screen: (sdk, step) => sdk.analytics.trackScreen(step.name),
  event: (sdk, step) => {
    const event = new sdk.CustomEvent(step.name, step.value ?? undefined, step.properties ?? undefined);
    if (step.transaction_id !== undefined) event.transactionId = step.transaction_id;
    if (step.interaction_type !== undefined) event.interactionType = step.interaction_type;
    if (step.interaction_id !== undefined) event.interactionId = step.interaction_id;
    return event.track();
  },
  identifiers: (sdk, step) => {
    const editor = sdk.analytics.associatedIdentifiers.edit();
    for (const [key, value] of Object.entries(step.add ?? {})) editor.add(key, value);
    for (const key of step.remove ?? []) editor.remove(key);
    return editor.apply();
  },
  'flag.get': (sdk, step) => sdk.components.featureFlags.get(step.name),
  'flag.interaction': async (sdk, step) => {
    const flag = await sdk.components.featureFlags.get(step.name);
    return sdk.components.featureFlags.trackInteraction(flag);
  },
  'preference_center.list': (sdk) => sdk.components.preferenceCenters.list(),
  'preference_center.get': (sdk, step) => sdk.components.preferenceCenters.get(step.id),
};

/**
 * Everything the runner asks of the page besides the SDK calls. It is one function, because it is
 * sent to the page as text: `(pageLibrary)().tree()`.
 */
export function pageLibrary() {
  const NOT_DRAWN = new Set(['SCRIPT', 'STYLE', 'LINK', 'META', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'TITLE', 'BASE']);
  const CLICKABLE =
    'button, [role=button], a[href], [role=link], input[type=button], input[type=submit], ' +
    'input[type=checkbox], input[type=radio], [role=radio], [role=checkbox], [role=switch], ' +
    '[role=option], [role=tab], [role=menuitem], select, summary, label';
  const FIELD = 'input:not([type=button]):not([type=submit]):not([type=checkbox]):not([type=radio]):not([type=hidden]), textarea, [contenteditable=true], [contenteditable=""], [role=textbox], select';

  const squash = (text) => (text ?? '').replace(/\s+/g, ' ').trim();
  const round = (number) => Math.round(number * 100) / 100;

  /** The elements the SDK added to the page: everything in the body that the harness did not put there. */
  const roots = () =>
    [...document.body.children, ...[...document.documentElement.children].filter((el) => el !== document.head && el !== document.body)]
      .flatMap((el) => (el.hasAttribute('data-harness') ? [...el.children] : [el]))
      .filter((el) => !NOT_DRAWN.has(el.tagName));

  let canvas;
  const colour = (value) => {
    if (!value) return null;
    let parts = null;
    const plain = value.match(/^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,/\s]+([\d.]+%?))?\s*\)$/);
    if (plain) {
      const alpha = plain[4] === undefined ? 1 : plain[4].endsWith('%') ? parseFloat(plain[4]) / 100 : parseFloat(plain[4]);
      parts = [Number(plain[1]), Number(plain[2]), Number(plain[3]), alpha * 255];
    } else {
      canvas ??= document.createElement('canvas').getContext('2d', { willReadFrequently: true });
      canvas.canvas.width = 1;
      canvas.canvas.height = 1;
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = '#000';
      canvas.fillStyle = value;
      canvas.fillRect(0, 0, 1, 1);
      parts = [...canvas.getImageData(0, 0, 1, 1).data];
    }
    return `#${parts.map((part) => Math.max(0, Math.min(255, Math.round(part))).toString(16).padStart(2, '0')).join('')}`;
  };
  const alphaOf = (hex) => (hex ? parseInt(hex.slice(7, 9), 16) / 255 : 0);

  const ownText = (el) =>
    squash([...el.childNodes].filter((node) => node.nodeType === 3).map((node) => node.textContent).join(' '));

  const FORMATS = new Set(['A', 'STRONG', 'B', 'EM', 'I', 'MARK', 'DEL', 'S', 'U', 'CODE', 'SUB', 'SUP', 'BR']);
  const TEXTS = new Set(['SPAN', 'P', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6']);

  /**
   * The text of a label with the words of the links and the formatted parts in it. Empty for an
   * element that is no label.
   */
  const labelText = (el) => {
    const children = [...el.children];
    const isLabel = ownText(el) || (TEXTS.has(el.tagName) && children.length > 0 && children.every((child) => FORMATS.has(child.tagName)));
    if (!isLabel) return '';
    const read = (part) => {
      if (part.nodeType === 3) return part.textContent;
      if (part.tagName === 'BR') return ' ';
      if (part !== el && !FORMATS.has(part.tagName)) return '';
      return [...part.childNodes].map(read).join('');
    };
    return squash(read(el));
  };

  const labelledBy = (el) => {
    const ids = el.getAttribute('aria-labelledby');
    if (!ids) return '';
    const scope = el.getRootNode();
    return squash(ids.split(/\s+/).map((id) => scope.getElementById?.(id)?.textContent ?? '').join(' '));
  };

  const givenName = (el) => squash(el.getAttribute('aria-label')) || labelledBy(el);

  /** The name a browser computes for a field, which its content is no part of. */
  const fieldName = (el) =>
    labelledBy(el) ||
    squash(el.getAttribute('aria-label')) ||
    squash([...(el.labels ?? [])].map((label) => label.textContent).join(' ')) ||
    squash(el.getAttribute('title')) ||
    squash(el.getAttribute('placeholder'));

  /** The name assistive technology would read: what a user means by "the control called X". */
  const nameOf = (el) =>
    givenName(el) ||
    (el.tagName === 'INPUT' && ['button', 'submit'].includes(el.type) ? squash(el.value) : '') ||
    squash(el.tagName === 'IMG' ? el.alt : '') ||
    squash(el.innerText ?? el.textContent) ||
    squash(el.querySelector?.('img[alt]')?.alt) ||
    squash(el.getAttribute('title'));

  const kindOf = (el, style, rect, background, inLabel) => {
    const tag = el.tagName;
    const role = el.getAttribute('role');
    const type = (el.getAttribute('type') ?? '').toLowerCase();
    if (tag === 'VIDEO') return 'video';
    if (tag === 'IFRAME') return /youtube|youtu\.be|vimeo|video/i.test(el.src) ? 'video' : 'web';
    if (role === 'switch') return 'toggle';
    if (role === 'checkbox' || (tag === 'INPUT' && type === 'checkbox')) return 'checkbox';
    if (role === 'radio' || (tag === 'INPUT' && type === 'radio')) return 'radio';
    if (tag === 'SELECT' || role === 'combobox' || role === 'listbox') return 'dropdown';
    if (tag === 'TEXTAREA' || role === 'textbox' || el.isContentEditable) return 'input';
    if (tag === 'INPUT') return ['button', 'submit', 'reset'].includes(type) ? 'button' : 'input';
    if (tag === 'BUTTON' || role === 'button' || role === 'link' || (tag === 'A' && el.hasAttribute('href'))) return 'button';
    if (tag === 'IMG' || tag === 'PICTURE' || role === 'img') return tag === 'svg' ? 'icon' : 'image';
    if (tag.toLowerCase() === 'svg') return 'icon';
    if (tag === 'CANVAS' || tag === 'HR' || tag === 'PROGRESS' || role === 'progressbar') return 'other';
    const children = [...el.children];
    // A page of a pager carries its identifier and takes the focus. Other views carry an
    // identifier too, and those also say how they sit in their stack.
    const isPage = (child) =>
      child.hasAttribute('data-scene-item-id') && child.hasAttribute('tabindex') && !child.hasAttribute('data-thomas-item');
    if (children.some(isPage)) return 'pager';
    if (
      children.length >= 2 &&
      children.every((child) => child.tagName.toLowerCase() === 'svg' && !child.hasAttribute('role') && child.querySelector('ellipse, circle, rect'))
    ) {
      return 'indicator';
    }
    const covers = rect.width >= innerWidth - 1 && rect.height >= innerHeight - 1;
    const alpha = alphaOf(background);
    if (covers && alpha > 0 && alpha < 1) return 'shade';
    if (!(inLabel && FORMATS.has(tag)) && labelText(el)) return 'label';
    const painted =
      alpha > 0 ||
      style.backgroundImage !== 'none' ||
      (style.borderTopStyle !== 'none' && parseFloat(style.borderTopWidth) > 0) ||
      (style.borderLeftStyle !== 'none' && parseFloat(style.borderLeftWidth) > 0) ||
      style.boxShadow !== 'none';
    return painted ? 'container' : null;
  };

  const LEAVES = new Set(['icon', 'image', 'video', 'radio', 'checkbox', 'toggle', 'indicator', 'input', 'dropdown']);

  /**
   * How far the top left, top right, bottom right and bottom left corner reach across and down.
   * Radii that do not fit beside each other on a side shrink, all by the same factor:
   * https://www.w3.org/TR/css-backgrounds-3/#corner-overlap
   */
  const cornersOf = (style, rect) => {
    const asked = ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map((corner) => {
      const [across, down = across] = style[`border${corner}Radius`].split(' ');
      return [[across, rect.width], [down, rect.height]].map(([value, side]) => {
        const number = parseFloat(value) || 0;
        return value.endsWith('%') ? (side * number) / 100 : number;
      });
    });
    const [topLeft, topRight, bottomRight, bottomLeft] = asked;
    const factor = Math.min(
      1,
      rect.width / (topLeft[0] + topRight[0]),
      rect.width / (bottomLeft[0] + bottomRight[0]),
      rect.height / (topLeft[1] + bottomLeft[1]),
      rect.height / (topRight[1] + bottomRight[1]),
    );
    return asked.map((corner) => corner.map((reach) => reach * factor));
  };

  /** The corners as the tree holds them: one number, or two when a corner is wider than high. */
  const radiusOf = (corners) =>
    corners.map((corner) => {
      const [across, down] = corner.map(round);
      return across === down ? across : [across, down];
    });

  const intersect = (a, b) => {
    const x = Math.max(a.x, b.x);
    const y = Math.max(a.y, b.y);
    const right = Math.min(a.x + a.w, b.x + b.w);
    const bottom = Math.min(a.y + a.h, b.y + b.h);
    return right > x && bottom > y ? { x, y, w: right - x, h: bottom - y } : null;
  };

  /**
   * Walks what the SDK drew, shadow roots and same-origin frames included, and calls `visit` for
   * each element with where it is and what its ancestors do to it.
   */
  const walk = (visit) => {
    const step = (el, path, context) => {
      if (el.nodeType !== 1 || NOT_DRAWN.has(el.tagName)) return;
      const view = el.ownerDocument.defaultView;
      const style = view.getComputedStyle(el);
      if (style.display === 'none') return;
      const box = el.getBoundingClientRect();
      const rect = { x: box.x + context.dx, y: box.y + context.dy, w: box.width, h: box.height, width: box.width, height: box.height };
      const opacity = context.opacity * parseFloat(style.opacity || '1');
      const hidden = context.hidden || style.visibility === 'hidden';
      // The SDK marks the pages of a pager that are not the current one this way.
      const inert =
        context.inert ||
        el.hasAttribute('inert') ||
        (el.getAttribute('aria-hidden') === 'true' && el.getAttribute('aria-disabled') === 'true');
      // An ancestor that hides its overflow does not clip a fixed element.
      const fixed = style.position === 'fixed';
      const clip = fixed ? context.viewport : context.clip;
      const shown = intersect(rect, clip);
      const here = { ...context, opacity, hidden, inert, clip, rounded: fixed ? null : context.rounded };
      const descend = visit(el, style, rect, path, { ...here, shown });
      if (descend === false) return;
      const clips = style.overflowX !== 'visible' || style.overflowY !== 'visible';
      const corners = cornersOf(style, rect);
      const next = {
        ...here,
        inButton: context.inButton || descend === 'button',
        inLabel: context.inLabel || descend === 'label',
        clip: clips ? (shown ?? { x: 0, y: 0, w: 0, h: 0 }) : clip,
        // The SDK may round a dialog on an element that paints nothing and cuts what is inside.
        rounded: clips && corners.flat().some((reach) => reach > 0) ? { x: rect.x, y: rect.y, w: rect.w, h: rect.h, corners } : here.rounded,
      };
      let index = 0;
      if (el.shadowRoot) for (const child of el.shadowRoot.children) step(child, `${path}/${index++}`, next);
      if (el.tagName === 'IFRAME') {
        let inner = null;
        try {
          inner = el.contentDocument;
        } catch {
          inner = null;
        }
        if (inner?.documentElement) {
          step(inner.documentElement, `${path}/${index++}`, {
            ...next,
            dx: rect.x + el.clientLeft,
            dy: rect.y + el.clientTop,
            clip: shown ?? { x: 0, y: 0, w: 0, h: 0 },
            viewport: shown ?? { x: 0, y: 0, w: 0, h: 0 },
          });
        }
        return;
      }
      for (const child of el.children) step(child, `${path}/${index++}`, next);
    };
    const viewport = { x: 0, y: 0, w: innerWidth, h: innerHeight };
    roots().forEach((root, index) =>
      step(root, String(index), { dx: 0, dy: 0, opacity: 1, hidden: false, inert: false, inButton: false, inLabel: false, clip: viewport, viewport, rounded: null }),
    );
  };

  /**
   * The rectangle of a link in a label from the top of its first line to the end of its last. The
   * browser measures it from the font instead, which says less of where the link is.
   */
  const lineBox = (el, style, rect) => {
    const line = parseFloat(style.lineHeight);
    if (style.display !== 'inline') return rect;
    const written = { ...rect, ...writtenPart(el, rect) };
    if (!Number.isFinite(line)) return written;
    const [first] = el.getClientRects();
    const more = first ? (line - first.height) / 2 : 0;
    return { ...written, y: rect.y - more, h: rect.h + 2 * more };
  };

  /**
   * Where the words of an element begin and end across. The browser counts the blank at the end of
   * a full line, which nobody sees.
   */
  const writtenPart = (el, rect) => {
    const range = el.ownerDocument.createRange();
    const words = [el, ...el.querySelectorAll('*')]
      .flatMap((part) => [...part.childNodes])
      .filter((part) => part.nodeType === 3)
      .flatMap((part) =>
        [...part.textContent.matchAll(/\S+/g)].flatMap((word) => {
          range.setStart(part, word.index);
          range.setEnd(part, word.index + word[0].length);
          return [...range.getClientRects()];
        }),
      );
    if (words.length === 0) return {};
    const left = Math.min(...words.map((word) => word.x));
    const right = Math.max(...words.map((word) => word.x + word.width));
    // In a frame the rectangles count from the corner of the frame.
    return { x: rect.x + left - el.getBoundingClientRect().x, w: right - left };
  };

  const SHAPES = new Set(['ellipse', 'circle', 'rect', 'path']);
  const ICON_SHAPES = new Set([...SHAPES, 'line', 'polyline', 'polygon']);

  /**
   * The fill of the uppermost shape that covers all of an SVG element, and its corners where the
   * shape tells them. The SDK draws the box of a checkbox and the dots of a pager that way.
   */
  const shapeOf = (el, view) => {
    const whole = el.getBoundingClientRect();
    const covers = (shape, style) => {
      const box = shape.getBoundingClientRect();
      const line = style.stroke === 'none' ? 0 : parseFloat(style.strokeWidth) / 2 || 0;
      return (
        Math.abs(box.x - line - whole.x) <= 1 &&
        Math.abs(box.y - line - whole.y) <= 1 &&
        Math.abs(box.width + 2 * line - whole.width) <= 1 &&
        Math.abs(box.height + 2 * line - whole.height) <= 1
      );
    };
    const found = [...el.querySelectorAll('*')]
      .filter((shape) => SHAPES.has(shape.tagName.toLowerCase()))
      .map((shape) => [shape, view.getComputedStyle(shape)])
      .filter(([shape, style]) => style.fill.startsWith('rgb') && covers(shape, style))
      .at(-1);
    if (!found) return null;
    const [shape, style] = found;
    const isRound = ['ellipse', 'circle'].includes(shape.tagName.toLowerCase());
    return { background: colour(style.fill), radius: isRound ? radiusOf(Array(4).fill([whole.width / 2, whole.height / 2])) : null };
  };

  /** The colour that every shape of an icon is painted in, or null when there is more than one. */
  const colourOfIcon = (el, view) => {
    const painted = [...el.querySelectorAll('*')]
      .filter((shape) => ICON_SHAPES.has(shape.tagName.toLowerCase()))
      .map((shape) => view.getComputedStyle(shape))
      .flatMap((style) => [style.fill, style.stroke])
      .filter((paint) => paint !== 'none')
      .map((paint) => (paint.startsWith('rgb') ? colour(paint) : null))
      .filter((paint) => paint === null || alphaOf(paint) > 0);
    return new Set(painted).size === 1 ? painted[0] : null;
  };

  /** The room that the scroll bars of an element take. What is painted there is not in the page. */
  const scrollbarsOf = (el, style, rect) => {
    if (![style.overflowX, style.overflowY].some((overflow) => ['auto', 'scroll'].includes(overflow))) return [];
    const border = (side) => parseFloat(style[`border${side}Width`]) || 0;
    const across = el.offsetWidth - el.clientLeft - border('Right') - el.clientWidth;
    const down = el.offsetHeight - el.clientTop - border('Bottom') - el.clientHeight;
    const [x, y] = [rect.x + el.clientLeft, rect.y + el.clientTop];
    const bars = [];
    if (across > 0) bars.push({ x: x + el.clientWidth, y, w: across, h: el.clientHeight });
    if (down > 0) bars.push({ x, y: y + el.clientHeight, w: el.clientWidth, h: down });
    return bars;
  };

  const SELECTABLE = new Set(['radio', 'checkbox', 'toggle']);

  /** Whether a radio button, a checkbox or a toggle holds a layout, and is no drawing by itself. */
  const holdsLayout = (el, kind) =>
    SELECTABLE.has(kind) && el.tagName !== 'svg' && [...el.children].some((child) => child.tagName.toLowerCase() !== 'svg');

  /**
   * The nodes without the box that fills a radio button, a checkbox or a toggle made of a layout.
   * The SDK paints the control as that box, so the control has its fill, corners, border and shadow.
   */
  const withoutOwnBoxes = (nodes) =>
    nodes.filter((box, index) => {
      const control = nodes[index - 1];
      if (
        box.kind !== 'container' ||
        box.background_image ||
        !SELECTABLE.has(control?.kind) ||
        !box.path.startsWith(`${control.path}/`) ||
        control.background !== null ||
        control.border ||
        control.shadow ||
        control.opacity !== box.opacity ||
        control.visible !== box.visible ||
        ['x', 'y', 'w', 'h'].some((side) => Math.abs(control[side] - box[side]) >= 0.5)
      ) {
        return true;
      }
      control.background = box.background;
      control.radius = box.radius;
      if (box.border) control.border = box.border;
      if (box.shadow) control.shadow = box.shadow;
      return false;
    });

  const CONTROLS = new Set(['button', 'input', 'toggle', 'checkbox', 'radio', 'dropdown']);

  const hasSameCorners = (one, other) => JSON.stringify(one.radius) === JSON.stringify(other.radius);

  /**
   * The nodes without the boxes that the SDK draws around a control and in its place. What shows of
   * such a box belongs to the control. A box stays when it shows beside or through its control.
   */
  const withoutFrames = (nodes) =>
    nodes.filter((frame, index) => {
      if (frame.kind !== 'container' || frame.background_image) return true;
      const control = nodes
        .slice(index + 1)
        .find((node) => CONTROLS.has(node.kind) && node.path.startsWith(`${frame.path}/`));
      // The frame of a text field runs around the field, so the field is smaller by its border.
      const isAt = (inset) =>
        Object.entries({ x: inset, y: inset, w: -2 * inset, h: -2 * inset }).every(
          ([side, by]) => Math.abs(control[side] - frame[side] - by) < 0.5,
        );
      if (
        !control ||
        control.opacity !== frame.opacity ||
        control.visible !== frame.visible ||
        !(isAt(0) || isAt(frame.border?.width ?? 0))
      ) {
        return true;
      }
      if (control.background === null) {
        control.background = frame.background;
        control.radius = frame.radius;
      } else if (frame.background !== null && (alphaOf(control.background) < 1 || !hasSameCorners(control, frame))) {
        return true;
      }
      if (frame.border) control.border ??= frame.border;
      if (frame.shadow) control.shadow ??= frame.shadow;
      return false;
    });

  /** The geometry of what the SDK drew, as `tree-<name>.json` holds it. */
  const tree = () => {
    const nodes = [];
    const rings = [];
    walk((el, style, rect, path, context) => {
      if (rect.w <= 0 || rect.h <= 0) return true;
      const visible = !context.hidden && context.opacity > 0 && context.shown !== null;
      if (visible && style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0) {
        rings.push({
          path,
          x: round(rect.x),
          y: round(rect.y),
          w: round(rect.w),
          h: round(rect.h),
          style: style.outlineStyle,
          width: parseFloat(style.outlineWidth),
          offset: parseFloat(style.outlineOffset),
          color: colour(style.outlineColor),
        });
      }
      const drawn = (kind, path, { x, y, w, h }, { background, radius }) => ({
        path,
        kind,
        text: null,
        x: round(x),
        y: round(y),
        w: round(w),
        h: round(h),
        color: null,
        background,
        font_family: null,
        font_size: null,
        font_weight: null,
        radius,
        opacity: round(context.opacity),
        visible,
        tag: el.tagName.toLowerCase(),
      });
      scrollbarsOf(el, style, rect).forEach((bar, index) =>
        nodes.push(drawn('scrollbar', `${path}:bar${index}`, bar, { background: null, radius: null })),
      );
      const background = alphaOf(colour(style.backgroundColor)) > 0 ? colour(style.backgroundColor) : null;
      let kind = kindOf(el, style, rect, background, context.inLabel);
      if (kind === 'label' && context.inButton) kind = null;
      if (kind === null) return true;
      const worded = kind === 'button' ? [el, ...el.querySelectorAll('*')].find((inner) => ownText(inner)) : el;
      const texted = worded ?? el;
      const font = texted === el ? style : texted.ownerDocument.defaultView.getComputedStyle(texted);
      const hasText = ['label', 'button', 'input', 'dropdown'].includes(kind);
      // A node that only holds others has no text of its own: its labels carry it.
      const unnamed = ['container', 'shade', 'pager', 'indicator', 'other'].includes(kind);
      const box = kind === 'button' && context.inLabel ? lineBox(el, style, rect) : rect;
      const cut = context.rounded;
      const paints = background !== null || style.backgroundImage !== 'none' || ['image', 'video', 'web'].includes(kind);
      const fills = cut !== null && ['x', 'y', 'w', 'h'].every((side) => Math.abs(rect[side] - cut[side]) < 0.5);
      const corners = cornersOf(style, rect).map((corner, at) =>
        paints && fills ? corner.map((reach, way) => Math.max(reach, cut.corners[at][way])) : corner,
      );
      const node = {
        path,
        kind,
        text: unnamed
          ? null
          : kind === 'label'
            ? labelText(el)
            : kind === 'input'
              ? squash(el.value ?? el.textContent) || squash(el.getAttribute('placeholder'))
              : kind === 'dropdown' && el.tagName === 'SELECT'
                ? squash(el.selectedOptions?.[0]?.textContent)
                : kind === 'icon' || kind === 'video' || kind === 'web'
                  ? squash(el.getAttribute('aria-label')) || squash(el.getAttribute('title'))
                  : nameOf(el),
        x: round(box.x),
        y: round(box.y),
        w: round(box.w),
        h: round(box.h),
        color: hasText && worded ? colour(font.color) : null,
        background,
        font_family: hasText ? font.fontFamily : null,
        font_size: hasText ? round(parseFloat(font.fontSize)) : null,
        font_weight: hasText ? Number(font.fontWeight) || font.fontWeight : null,
        radius: radiusOf(corners),
        opacity: round(context.opacity),
        visible,
        tag: el.tagName.toLowerCase(),
      };
      const part = hasText && visible ? intersect(box, context.clip) : null;
      const shown = part && { x: round(part.x), y: round(part.y), w: round(part.w), h: round(part.h) };
      if (shown && ['x', 'y', 'w', 'h'].some((side) => shown[side] !== node[side])) node.shown = shown;
      const role = el.getAttribute('role');
      if (role) node.role = role;
      if (el.hasAttribute('data-scene-item-id')) node.item_id = el.getAttribute('data-scene-item-id');
      if (kind === 'image') {
        node.src = el.currentSrc || el.src || null;
        node.loaded = Boolean(el.complete && el.naturalWidth > 0);
        node.natural = el.naturalWidth ? { w: el.naturalWidth, h: el.naturalHeight } : null;
        node.fit = style.objectFit;
      }
      if (kind === 'video' || kind === 'web') node.src = el.currentSrc || el.src || null;
      if (kind === 'input' || kind === 'dropdown') node.name = fieldName(el);
      if (kind === 'input') {
        node.placeholder = el.getAttribute('placeholder');
        node.input_type = el.getAttribute('type');
      }
      if (kind === 'dropdown' && el.tagName === 'SELECT') {
        node.multiple = el.multiple;
        node.options = [...el.options].map((option) => squash(option.textContent));
      }
      if (kind === 'icon') node.color = colourOfIcon(el, el.ownerDocument.defaultView);
      const isLayout = holdsLayout(el, kind);
      if (SELECTABLE.has(kind)) {
        if (background === null && !isLayout) Object.assign(node, shapeOf(el, el.ownerDocument.defaultView));
        node.checked = el.getAttribute('aria-checked') ?? (typeof el.checked === 'boolean' ? String(el.checked) : null);
      }
      if (style.backgroundImage !== 'none') node.background_image = style.backgroundImage.slice(0, 300);
      if (parseFloat(style.borderTopWidth) > 0 && style.borderTopStyle !== 'none') {
        node.border = { width: round(parseFloat(style.borderTopWidth)), color: colour(style.borderTopColor) };
      }
      if (style.boxShadow !== 'none') node.shadow = style.boxShadow;
      if (hasText) {
        node.text_align = font.textAlign;
        node.line_height = font.lineHeight;
      }
      const isMark = kind === 'container' && context.inLabel && FORMATS.has(el.tagName);
      if (isMark) node.marked = squash(el.textContent);
      const lines = isMark ? [...el.getClientRects()].filter((line) => line.width > 0) : [];
      if (lines.length > 1) {
        const [dx, dy] = [rect.x - Math.min(...lines.map((line) => line.x)), rect.y - Math.min(...lines.map((line) => line.y))];
        lines.forEach((line, index) =>
          nodes.push({
            ...node,
            path: index === 0 ? path : `${path}:${index}`,
            x: round(line.x + dx),
            y: round(line.y + dy),
            w: round(line.width),
            h: round(line.height),
          }),
        );
        return true;
      }
      nodes.push(node);
      if (kind === 'indicator') {
        [...el.children].forEach((dot, index) => {
          const { x, y, width, height } = dot.getBoundingClientRect();
          const box = { x: x + context.dx, y: y + context.dy, w: width, h: height };
          const shape = shapeOf(dot, el.ownerDocument.defaultView) ?? { background: null, radius: null };
          nodes.push(drawn('container', `${path}/${index}`, box, shape));
        });
      }
      if (kind === 'button' || kind === 'label') return kind;
      return isLayout || !LEAVES.has(kind);
    });
    return { viewport: { w: innerWidth, h: innerHeight }, nodes: withoutFrames(withoutOwnBoxes(nodes)), rings };
  };

  /** Whether an in-app message is on screen, and the elements that hold it. */
  const scene = () => {
    const drawn = tree().nodes.filter((node) => node.visible);
    return {
      on_screen: drawn.length > 0,
      nodes: drawn.length,
      roots: roots().map((root) => {
        const box = root.getBoundingClientRect();
        return {
          tag: root.tagName.toLowerCase(),
          class: root.getAttribute('class'),
          children: [...root.children].map((child) => `${child.tagName.toLowerCase()}.${child.getAttribute('class') ?? ''}`),
          rect: [box.x, box.y, box.width, box.height].map(round),
        };
      }),
    };
  };

  /** Every animation and transition on what the SDK drew: the running ones and the configured ones. */
  const motion = () => {
    const inside = (el) => roots().some((root) => root === el || root.contains(el));
    const describe = (el) => `${el.tagName.toLowerCase()}${el.getAttribute('class') ? `.${el.getAttribute('class').split(/\s+/).join('.')}` : ''}${el.getAttribute('role') ? `[role=${el.getAttribute('role')}]` : ''}`;
    const running = document.getAnimations().filter((animation) => animation.effect?.target && inside(animation.effect.target)).map((animation) => {
      const timing = animation.effect.getComputedTiming();
      return {
        on: describe(animation.effect.target),
        name: animation.animationName ?? animation.transitionProperty ?? null,
        kind: animation.constructor.name,
        state: animation.playState,
        duration_ms: timing.duration,
        delay_ms: timing.delay,
        easing: animation.effect.getTiming().easing,
        fill: timing.fill,
        keyframes: animation.effect.getKeyframes?.().map((frame) => {
          const { offset, easing, composite, computedOffset, ...properties } = frame;
          return { offset: computedOffset, ...properties };
        }),
      };
    });
    const configured = [];
    walk((el, style) => {
      const animated = style.animationName !== 'none' && style.animationDuration !== '0s';
      const moving = style.transitionDuration.split(',').some((duration) => parseFloat(duration) > 0);
      if (animated || moving) {
        configured.push({
          on: describe(el),
          animation: animated ? `${style.animationName} ${style.animationDuration} ${style.animationTimingFunction} delay ${style.animationDelay} fill ${style.animationFillMode}` : null,
          transition: moving ? `${style.transitionProperty} ${style.transitionDuration} ${style.transitionTimingFunction} delay ${style.transitionDelay}` : null,
        });
      }
      return true;
    });
    return { running, configured };
  };

  /** How many animations and transitions on what the SDK drew are still running and will end. */
  const moving = () => {
    const inside = (el) => roots().some((root) => root === el || root.contains(el));
    return document.getAnimations().filter((animation) => {
      const target = animation.effect?.target;
      const ends = Number.isFinite(animation.effect?.getComputedTiming().endTime);
      return target && inside(target) && ends && ['running', 'pending'].includes(animation.playState);
    }).length;
  };

  /**
   * The element a tree node was made from, by its path. For a button it is the element that holds
   * the button's text, since that is the one whose font the node reports.
   */
  const textElement = (path) => {
    let found = null;
    walk((el, style, rect, at) => {
      if (at === path) found = el;
      return found === null && (path === at || path.startsWith(`${at}/`));
    });
    if (!found) return null;
    return [found, ...found.querySelectorAll('*')].find((inner) => ownText(inner)) ?? found;
  };

  const centre = (el, context, rect) => {
    const shown = context.shown ?? { x: rect.x, y: rect.y, w: rect.w, h: rect.h };
    return { x: round(shown.x + shown.w / 2), y: round(shown.y + shown.h / 2) };
  };

  const collect = (selector) => {
    const found = [];
    walk((el, style, rect, path, context) => {
      if (el.matches(selector)) found.push({ el, rect, context, path });
      return true;
    });
    return found;
  };

  const usable = (entry) =>
    entry.rect.w > 0 &&
    entry.rect.h > 0 &&
    !entry.context.hidden &&
    !entry.context.inert &&
    entry.context.opacity > 0 &&
    entry.context.shown !== null;

  /** The point to click for the control with this visible text or accessible name. */
  const clickTarget = (text, index) => {
    const wanted = squash(text);
    const all = collect(CLICKABLE).filter(usable).map((entry) => ({ ...entry, name: nameOf(entry.el) }));
    let matches = all.filter((entry) => entry.name === wanted);
    if (matches.length === 0) matches = all.filter((entry) => entry.name.toLowerCase() === wanted.toLowerCase());
    // A label that wraps its control and the control itself are one thing to click.
    matches = matches.filter((entry) => !matches.some((other) => other !== entry && entry.el.contains(other.el)));
    if (matches.length === 0) {
      const labels = collect('*').filter(usable);
      const parts = labels.filter((entry) => ownText(entry.el) === wanted);
      const texts = parts.length > 0 ? parts : labels.filter((entry) => labelText(entry.el) === wanted);
      matches = texts.map((entry) => ({ ...entry, name: wanted }));
    }
    const names = [...new Set(all.map((entry) => entry.name).filter(Boolean))].slice(0, 40);
    if (matches.length <= index) return { found: false, count: matches.length, controls: names };
    const chosen = matches[index];
    const point = centre(chosen.el, chosen.context, chosen.rect);
    const hit = chosen.context.dx === 0 && chosen.context.dy === 0 ? document.elementFromPoint(point.x, point.y) : null;
    return {
      found: true,
      count: matches.length,
      ...point,
      tag: chosen.el.tagName.toLowerCase(),
      role: chosen.el.getAttribute('role'),
      name: chosen.name,
      hit: hit ? (chosen.el === hit || chosen.el.contains(hit) || hit.contains(chosen.el) ? 'target' : `${hit.tagName.toLowerCase()}.${hit.getAttribute('class') ?? ''}`) : null,
    };
  };

  const fieldLabels = (el) => {
    const labels = [el.getAttribute('aria-label'), labelledBy(el), el.getAttribute('placeholder'), el.getAttribute('title'), el.getAttribute('name')];
    for (const label of el.labels ?? []) labels.push(label.textContent);
    const wrapping = el.closest('label');
    if (wrapping) labels.push(wrapping.textContent);
    return labels.map(squash).filter(Boolean);
  };

  /** The point to click for the field with this label or placeholder. */
  const fieldTarget = (label) => {
    const wanted = squash(label).toLowerCase();
    const all = collect(FIELD).filter(usable).map((entry) => ({ ...entry, labels: fieldLabels(entry.el) }));
    const chosen = all.find((entry) => entry.labels.some((each) => each.toLowerCase() === wanted));
    if (!chosen) return { found: false, fields: all.map((entry) => entry.labels) };
    return { found: true, ...centre(chosen.el, chosen.context, chosen.rect), tag: chosen.el.tagName.toLowerCase(), labels: chosen.labels };
  };

  /** Where the keyboard focus is, through shadow roots. */
  const focus = () => {
    const chain = [];
    let active = document.activeElement;
    while (active) {
      chain.push({
        tag: active.tagName.toLowerCase(),
        class: active.getAttribute('class'),
        role: active.getAttribute('role'),
        tabindex: active.getAttribute('tabindex'),
        name: nameOf(active).slice(0, 80),
        item_id: active.getAttribute('data-scene-item-id'),
        in_sdk: roots().some((root) => root === active || root.contains(active)),
      });
      active = active.shadowRoot?.activeElement ?? null;
    }
    return { has_focus: document.hasFocus(), chain };
  };

  /** Names, and only names, of what the SDK stored in this origin. */
  const storage = async () => {
    const names = (read) => {
      try {
        return read();
      } catch (error) {
        return { error: String(error) };
      }
    };
    const databases = indexedDB.databases ? await indexedDB.databases().catch((error) => ({ error: String(error) })) : [];
    const registrations = navigator.serviceWorker
      ? await navigator.serviceWorker.getRegistrations().catch((error) => ({ error: String(error) }))
      : null;
    return {
      secure_context: isSecureContext,
      local_storage: names(() => Object.keys(localStorage).sort()),
      session_storage: names(() => Object.keys(sessionStorage).sort()),
      indexed_db: Array.isArray(databases) ? databases.map((database) => ({ name: database.name, version: database.version })) : databases,
      cookies: names(() => document.cookie.split(';').map((cookie) => cookie.split('=')[0].trim()).filter(Boolean).sort()),
      caches: self.caches ? await caches.keys().catch((error) => ({ error: String(error) })) : null,
      service_workers: Array.isArray(registrations) ? registrations.map((registration) => registration.scope) : registrations,
      notification_permission: self.Notification ? Notification.permission : null,
    };
  };

  /** The whole DOM the SDK made, as text, for a person who wants to see how it draws. */
  const dom = () => {
    const lines = [];
    walk((el, style, rect, path, context) => {
      const attributes = [...el.attributes]
        .filter((attribute) => attribute.name !== 'style' && attribute.name !== 'd')
        .map((attribute) => `${attribute.name}=${JSON.stringify(attribute.value.slice(0, 80))}`)
        .join(' ');
      const text = ownText(el);
      lines.push(
        `${'  '.repeat(path.split('/').length - 1)}${el.tagName.toLowerCase()} ${attributes} [${[rect.x, rect.y, rect.w, rect.h].map(Math.round).join(',')}]` +
          ` position=${style.position} display=${style.display}` +
          (style.zIndex !== 'auto' ? ` z=${style.zIndex}` : '') +
          (alphaOf(colour(style.backgroundColor)) > 0 ? ` background=${style.backgroundColor}` : '') +
          (context.hidden ? ' hidden' : '') +
          (text ? ` font=${style.fontFamily}/${style.fontSize}/${style.fontWeight} color=${style.color} text=${JSON.stringify(text.slice(0, 60))}` : ''),
      );
      return el.tagName.toLowerCase() !== 'svg';
    });
    return lines.join('\n');
  };

  return { tree, scene, motion, moving, textElement, clickTarget, fieldTarget, focus, storage, dom };
}
