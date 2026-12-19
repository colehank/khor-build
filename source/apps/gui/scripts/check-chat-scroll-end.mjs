// Drive the production hook one event at a time. Count synchronous geometry
// reads, independent of browser frame scheduling or how fast a runner is.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';

const source = stripTypeScriptTypes(readFileSync('src/hooks/use-chat-scroll.ts', 'utf8'))
  .replace(/^import .*$/gm, '').replace('export function useChatScroll', 'function useChatScroll');
const listeners = new Map(), effects = [];
let resize, reads = 0, height = 600;
class WheelEvent { deltaY = -100; }
const host = {
  useCallback: fn => fn, useRef: current => ({current}), useLayoutEffect: fn => effects.push(fn),
  useState: initial => [initial, change => {initial = typeof change === 'function' ? change(initial) : change;}],
  document: new EventTarget(), window: new EventTarget(), historyComposerRoom: () => 0,
  requestAnimationFrame: () => 1, cancelAnimationFrame: () => {},
  Element: class {}, PointerEvent: class {}, KeyboardEvent: class {}, WheelEvent,
  ResizeObserver: class { constructor(fn) { resize = fn; } observe() {} disconnect() {} },
};
const mount = Function(...Object.keys(host), source+'\nreturn useChatScroll;')(...Object.values(host));
const chat = mount(0, true);
const pane = {
  addEventListener: (name, fn) => listeners.set(name, fn), removeEventListener: name => listeners.delete(name),
  onscrollend: null, scrollTop: 0, scrollHeight: 2400, get clientHeight() { reads++; return height; },
};
chat.scroller.current = pane;
chat.column.current = {};
const cleanup = effects.map(fn => fn());
assert.equal(pane.scrollTop, 1800);
function pan(dy) {
  listeners.get('wheel')(Object.assign(new WheelEvent(), {deltaY: dy}));
  pane.scrollTop += dy;
  chat.onScroll();
}
pan(-100);
reads = 0;
listeners.get('scrollend')();
assert.equal(reads, 0, 'a settled virtual pan should not force a second layout');
assert.equal(pane.scrollTop, 1700);
assert.equal(chat.following.current, false);

pan(-100);
height = 400;
resize();
reads = 0;
listeners.get('scrollend')();
assert(reads > 0, 'an intervening viewport resize must still settle after a pan');
assert.equal(pane.scrollTop, 1600);
pan(400);
assert.equal(chat.following.current, true);
pane.scrollHeight += 100;
listeners.get('scrollend')();
assert.equal(pane.scrollTop, 2100, 'returning to latest still follows appended text');
for (const dispose of cleanup) dispose?.();
assert.equal(listeners.size, 0);
