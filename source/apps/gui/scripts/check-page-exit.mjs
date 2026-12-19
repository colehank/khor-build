// Real PageExitBroker and the real held ledger; only native IPC promises are
// controlled. This is the C1 ordering/epoch regression for Android's
// process-wide proxy: close pages -> drop borrows -> retarget tabs.
import assert from 'node:assert/strict';
import {build} from 'esbuild';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
const gui = fileURLToPath(new URL('..', import.meta.url));
const bundled = await build({
  stdin: {contents: 'export * from "./src/lib/page-exit.ts"; export * from "./src/views/held.ts";', resolveDir: gui, loader: 'ts'},
  bundle: true, write: false, format: 'esm', platform: 'node',
  alias: {'@': join(gui, 'src')},
  plugins: [{name: 'native-boundary', setup(b) {
    b.onResolve({filter: /^@\/api$/}, () => ({path: 'native', namespace: 'fixture'}));
    b.onLoad({filter: /.*/, namespace: 'fixture'}, () => ({loader: 'js', contents: 'const n=()=>globalThis.__pageExitNative;export const openPage=(...a)=>n().open(...a);export const closePage=t=>n().close(t);export const dropWebBorrow=s=>n().drop(s);'}));
  }}],
});
let serial = 0;
const m = await import(`data:text/javascript;base64,${Buffer.from(bundled.outputFiles[0].text).toString('base64')}#${serial++}`);
const deferred = () => { let resolve, reject; const promise = new Promise((yes, no) => { resolve = yes; reject = no; }); return {promise, resolve, reject}; };
const settle = async () => { for (let i = 0; i < 16; i++) await Promise.resolve(); };
const A = {deviceId: 'dev-a', machine: 'alpha', direct: false};
const B = {deviceId: 'dev-b', machine: 'beta', direct: false};
const C = {deviceId: 'local', machine: 'my-pad', direct: true};
assert.deepEqual(m.pageExitOf({id: 'dev-a', name: 'alpha', me: false}), A);
assert.deepEqual(m.pageExitOf({id: 'local', name: 'my-pad', me: true}), C, 'direct keeps the row name but is marked direct');
assert.equal(m.samePageExit(A, {...A}), true);
assert.equal(m.samePageExit(A, {...A, direct: true}), false);
assert.deepEqual(
  m.planPageTabRetarget(B, [
    {id: 'p1', device: 'dev-a', url: 'https://a.test', title: 'A'},
    {id: 'p2', device: 'dev-b', url: 'https://b.test', title: 'B'},
    {id: 'p3', device: '', url: 'https://x.test', title: 'X'},
  ], [
    {id: 'c1', device: 'dev-a', url: 'https://c.test', title: 'C', view: 'page'},
    {id: 'c2', device: 'dev-a', url: 'README.md', title: 'README', view: 'file'},
    {id: 'c3', device: 'dev-b', url: 'https://d.test', title: 'D', view: 'page'},
  ]),
  [
    {kind: 'page', id: 'p1', deviceId: 'dev-b', url: 'https://a.test', title: 'A'},
    {kind: 'page', id: 'p3', deviceId: 'dev-b', url: 'https://x.test', title: 'X'},
    {kind: 'content', id: 'c1', deviceId: 'dev-b', url: 'https://c.test', title: 'C', view: 'page'},
  ],
  'every page-kind tab and only view=page content tabs move; already-on-exit rows stay',
);
const calls = [];
globalThis.__pageExitNative = {
  open: (tab, machine, url) => Promise.resolve({session: 's-'+tab, addr: 'http://127.0.0.1:1'}),
  close: (tab) => Promise.resolve(),
  drop: (session) => Promise.resolve(),
};
function fixture(onCall) {
  calls.length = 0;
  const hooks = onCall || {};
  const dep = (name) => async () => { calls.push(name); return hooks[name]?.(); };
  return {calls, deps: {closePages: dep('close'), dropBorrows: dep('drop'), retargetTabs: async (next) => { calls.push('retarget:'+next.deviceId); return hooks.retarget?.(next); }}};
}

// 1. Initial state, publication, current exit/epoch, same-exit no-op.
{
  const f = fixture();
  const broker = new m.PageExitBroker(f.deps);
  assert.equal(broker.getSnapshot().exit, null);
  assert.equal(broker.getSnapshot().epoch, 0);
  let heard = 0; const un = broker.subscribe(() => heard++);
  await broker.switchTo(A);
  assert.deepEqual(f.calls, ['close', 'drop', 'retarget:dev-a']);
  assert.deepEqual(broker.getSnapshot(), {exit: A, epoch: 1, switching: false, error: null});
  assert.equal(heard >= 2, true, 'switching and settled both published');
  assert.equal(broker.allows(1, A), true);
  assert.equal(broker.allows(0, A), false);
  assert.equal(broker.allows(1, B), false);
  await broker.switchTo({...A});
  assert.deepEqual(f.calls, ['close', 'drop', 'retarget:dev-a'], 'same settled exit is a no-op');
  assert.equal(broker.getSnapshot().epoch, 1);
  un();
}

// 2. Epoch/exit invalidated the moment a switch starts; deps run strictly in order.
{
  const close = deferred(), drop = deferred(), retarget = deferred();
  let gated = false;
  const f = fixture({close: () => gated ? close.promise : undefined, drop: () => gated ? drop.promise : undefined, retarget: () => gated ? retarget.promise : undefined});
  const broker = new m.PageExitBroker(f.deps);
  await broker.switchTo(A);
  gated = true;
  f.calls.length = 0;
  const switching = broker.switchTo(B);
  await settle();
  assert.deepEqual(broker.getSnapshot(), {exit: null, epoch: 2, switching: true, error: null});
  assert.equal(broker.allows(1, A), false);
  assert.equal(broker.allows(2, B), false, 'the new exit is not allowed before retarget completes');
  await settle();
  assert.deepEqual(f.calls, ['close']);
  close.resolve(); await settle();
  assert.deepEqual(f.calls, ['close', 'drop']);
  drop.resolve(); await settle();
  assert.deepEqual(f.calls, ['close', 'drop', 'retarget:dev-b']);
  retarget.resolve(); await switching;
  assert.deepEqual(broker.getSnapshot(), {exit: B, epoch: 2, switching: false, error: null});
  assert.equal(broker.allows(2, B), true);
}

// 3. Two switches never overlap: B waits for A to finish all three phases.
{
  calls.length = 0;
  const gates = Array.from({length: 6}, deferred);
  let gi = 0;
  const broker = new m.PageExitBroker({
    closePages: async () => { calls.push('close'); await gates[gi++].promise; },
    dropBorrows: async () => { calls.push('drop'); await gates[gi++].promise; },
    retargetTabs: async (next) => { calls.push('retarget:'+next.deviceId); await gates[gi++].promise; },
  });
  const pa = broker.switchTo(A), pb = broker.switchTo(B);
  await settle();
  assert.deepEqual(calls, ['close']);
  assert.equal(broker.getSnapshot().epoch, 1);
  gates[0].resolve(); await settle(); assert.deepEqual(calls, ['close', 'drop']); assert.equal(broker.getSnapshot().epoch, 1);
  gates[1].resolve(); await settle(); assert.deepEqual(calls, ['close', 'drop', 'retarget:dev-a']);
  gates[2].resolve(); await pa; await settle();
  assert.deepEqual(calls, ['close', 'drop', 'retarget:dev-a', 'close']);
  assert.equal(broker.getSnapshot().switching, true);
  assert.equal(broker.getSnapshot().epoch, 2, 'B starts only after A has landed');
  gates[3].resolve(); await settle(); assert.deepEqual(calls.slice(-2), ['close', 'drop']);
  gates[4].resolve(); await settle(); assert.deepEqual(calls.slice(-1), ['retarget:dev-b']);
  gates[5].resolve(); await pb;
  assert.deepEqual(broker.getSnapshot(), {exit: B, epoch: 2, switching: false, error: null});
}

// 4. Failure in close: no drop, no retarget, no allowed exit; the next switch can run.
{
  let fail = true;
  calls.length = 0;
  const broker = new m.PageExitBroker({
    closePages: async () => { calls.push('close'); if (fail) throw new Error('window stuck'); },
    dropBorrows: async () => { calls.push('drop'); },
    retargetTabs: async (next) => { calls.push('retarget:'+next.deviceId); },
  });
  await assert.rejects(broker.switchTo(A), /window stuck/);
  assert.deepEqual(calls, ['close']);
  assert.deepEqual(broker.getSnapshot(), {exit: null, epoch: 1, switching: false, error: 'window stuck'});
  assert.equal(broker.allows(1, A), false);
  fail = false;
  await broker.switchTo(B);
  assert.deepEqual(broker.getSnapshot(), {exit: B, epoch: 2, switching: false, error: null});
  assert.deepEqual(calls, ['close', 'close', 'drop', 'retarget:dev-b']);
}

// 5. Failure in retarget: pages/borrows were already released; no stale exit is allowed.
{
  calls.length = 0;
  const broker = new m.PageExitBroker({
    closePages: async () => { calls.push('close'); },
    dropBorrows: async () => { calls.push('drop'); },
    retargetTabs: async () => { calls.push('retarget'); throw new Error('tab write refused'); },
  });
  await assert.rejects(broker.switchTo(C), /tab write refused/);
  assert.deepEqual(calls, ['close', 'drop', 'retarget']);
  assert.deepEqual(broker.getSnapshot(), {exit: null, epoch: 1, switching: false, error: 'tab write refused'});
}

// 6. Real held ledger through the broker: all owned pages closed, all borrows dropped,
//    close settling gates drop; drop settling gates retarget.
{
  const gate = {close: deferred(), drop: deferred()};
  globalThis.__pageExitNative.close = (tab) => { calls.push('native-close:'+tab); return gate.close.promise; };
  globalThis.__pageExitNative.drop = (session) => { calls.push('native-drop:'+session); return gate.drop.promise; };
  calls.length = 0;
  m.releasePages(['one', 'two'], 'page');
  m.holdPage('one', 'page'); m.holdPage('two', 'page');
  m.holdBorrow('dev-a', 'session-a', 'page'); m.holdBorrow('dev-b', 'session-b', 'page');
  const retargetGate = deferred();
  const broker = new m.PageExitBroker({
    closePages: m.closeAllPages,
    dropBorrows: m.dropAllBorrows,
    retargetTabs: async (next) => { calls.push('retarget:'+next.deviceId); await retargetGate.promise; },
  });
  const p = broker.switchTo(C);
  await settle();
  assert.deepEqual(calls.sort(), ['native-close:one', 'native-close:two'], 'both owned pages closed first; drop waits for close');
  assert.equal(broker.getSnapshot().switching, true);
  assert.deepEqual(m.livePages(), []);
  gate.close.resolve(); await settle();
  assert.deepEqual(calls.slice(-2).sort(), ['native-drop:session-a', 'native-drop:session-b'], 'all borrows dropped after pages closed');
  assert.equal(calls.includes('retarget:local'), false);
  gate.drop.resolve(); await settle();
  assert.equal(calls.at(-1), 'retarget:local');
  retargetGate.resolve(); await p;
  assert.deepEqual(broker.getSnapshot(), {exit: C, epoch: 1, switching: false, error: null});
  assert.equal(m.livePages().length, 0);
}
console.log('page exits: all ordering/epoch cases passed');
